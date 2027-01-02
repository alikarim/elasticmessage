//! TLS terminates here. Both transports pass original EM frames to Room::dispatch.
use crate::{
    Credential, Failure, Room,
    agent::{self, Control},
    room::Access,
    rpc::{MAX_REPLY, MAX_REQUEST, Reply},
};
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{
        Path, State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use serde_json::{Value, json};
use std::{io, sync::Arc, time::Duration};
use tokio::{
    net::TcpListener,
    sync::{OwnedSemaphorePermit, Semaphore, watch},
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        self, ServerConfig,
        pki_types::{CertificateDer, PrivateKeyDer},
    },
};

const CONNECTIONS: usize = 32;
const IO: Duration = Duration::from_secs(5);
// Completed replies occupy a slot until written. The revision watch only
// retains the latest revision, independent of how many changes occur.
pub(crate) const IN_FLIGHT: usize = 8;

#[derive(Clone)]
struct Connection {
    room: Room,
    shutdown: watch::Receiver<()>,
    // Retain the connection budget across HTTP upgrade.
    _permit: Arc<OwnedSemaphorePermit>,
}

impl Failure {
    fn status(self) -> StatusCode {
        match self {
            Self::Unauthenticated => StatusCode::UNAUTHORIZED,
            Self::Denied | Self::StaleEpoch => StatusCode::FORBIDDEN,
            Self::Conflict | Self::NotApplied => StatusCode::CONFLICT,
            Self::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

fn response(code: StatusCode, body: String) -> Response {
    (
        code,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        response(
            self.failure.map_or(StatusCode::OK, Failure::status),
            self.body,
        )
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        self.reply(&Value::Null).into_response()
    }
}

async fn capabilities(State(c): State<Connection>) -> Response {
    let mut caps = json!({
        "v": em_protocol::VERSION,
        "auth": ["bearer"],
        "max_frame_bytes": MAX_REQUEST,
        "max_reply_bytes": MAX_REPLY,
        "max_in_flight": IN_FLIGHT,
        "methods": ["message.send", "client.receipt", "messages.list", "participants.list", "changes.wait"]
    });
    if c.room.leased {
        caps["presence_ttl_s"] = json!(crate::leases::PRESENCE_MS / 1000);
        caps["eviction_ttl_s"] = json!(crate::leases::EVICTION_MS / 1000);
        caps["request_summaries"] = json!(true);
        if let Some(methods) = caps["methods"].as_array_mut() {
            methods.extend(
                [
                    "session.open",
                    "session.state",
                    "session.ref",
                    "session.end",
                    "session.evict",
                    "host.heartbeat",
                    "delivery.take",
                    "delivery.confirm",
                    "delivery.release",
                    "delivery.wait",
                    "request.checked",
                    "requests.list",
                ]
                .map(Value::from),
            );
        }
    }
    if c.room.durable {
        if c.room.run(|_| Ok(())).await.is_err() {
            return Failure::Unavailable.into_response();
        }
        caps["operation_id"] = json!(true);
        caps["methods"]
            .as_array_mut()
            .expect("methods")
            .extend(["request.inspect", "request.retry", "request.close"].map(Value::from));
    }
    response(StatusCode::OK, caps.to_string())
}

async fn ready(State(c): State<Connection>) -> Result<StatusCode, Failure> {
    c.room.run(|_| Ok(StatusCode::OK)).await
}

async fn login(
    c: &Connection,
    room: &str,
    uri: &Uri,
    headers: &HeaderMap,
) -> Result<Access, Failure> {
    if uri.query().is_some() || headers.contains_key(header::ORIGIN) {
        return Err(Failure::Denied);
    }
    let mut tokens = headers.get_all(header::AUTHORIZATION).iter();
    let value = tokens
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '));
    let Some((scheme, secret)) = value else {
        return Err(Failure::Unauthenticated);
    };
    if !scheme.eq_ignore_ascii_case("Bearer") || tokens.next().is_some() {
        return Err(Failure::Unauthenticated);
    }
    c.room.login(room, Credential::bearer(secret)?).await
}

fn idempotency(headers: &HeaderMap) -> Result<Option<String>, Failure> {
    let mut keys = headers.get_all("idempotency-key").iter();
    let key = keys
        .next()
        .map(|v| {
            v.to_str()
                .ok()
                .filter(|s| em_protocol::id_ok(s, "op_"))
                .map(str::to_owned)
                .ok_or(Failure::Denied)
        })
        .transpose()?;
    if keys.next().is_some() {
        return Err(Failure::Denied);
    }
    Ok(key)
}

async fn rpc(
    State(c): State<Connection>,
    Path(room): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Result<Reply, Failure> {
    let access = login(&c, &room, &uri, &headers).await?;
    let bytes = timeout(IO, to_bytes(body, MAX_REQUEST))
        .await
        .map_err(|_| Failure::Unavailable)?
        .map_err(|_| Failure::TooLarge)?;
    let result = c
        .room
        .dispatch_key(&access, &bytes, idempotency(&headers)?)
        .await;
    if result.failure.is_none() {
        c.room.run(move |s| s.check(&access)).await?;
    }
    Ok(result)
}

async fn control(
    State(c): State<Connection>,
    Path(path): Path<std::collections::HashMap<String, String>>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Failure> {
    let access = login(&c, &path["room"], &uri, &headers).await?;
    let mut key = idempotency(&headers)?;
    let action = if let Some(sid) = path.get("session") {
        Control::Evict(sid.clone())
    } else if uri.path().ends_with("/participants") {
        Control::Participants
    } else {
        Control::Reconcile(key.take())
    };
    let raw = timeout(IO, to_bytes(body, MAX_REQUEST))
        .await
        .map_err(|_| Failure::Unavailable)?
        .map_err(|_| Failure::TooLarge)?;
    let text = std::str::from_utf8(&raw).map_err(|_| Failure::Denied)?;
    em_protocol::read(text).map_err(|_| Failure::Denied)?;
    let mut args = crate::rpc::unique_params(&mut serde_json::Deserializer::from_str(text))
        .map_err(|_| Failure::Denied)?;
    crate::rpc::merge_key(&mut args, key)?;
    let who = access.clone();
    let result = c
        .room
        .run(move |s| agent::control(s, &who, action, args))
        .await?;
    c.room.run(move |s| s.check(&access)).await?;
    Ok(response(StatusCode::OK, result.to_string()))
}

async fn upgrade(
    State(mut c): State<Connection>,
    Path(room): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, Failure> {
    let access = login(&c, &room, &uri, &headers).await?;
    Ok(ws
        .max_message_size(MAX_REQUEST)
        .max_frame_size(MAX_REQUEST)
        .write_buffer_size(0)
        .max_write_buffer_size(MAX_REPLY + 1024)
        .on_upgrade(move |socket| async move {
            tokio::select! {
                _ = c.shutdown.changed() => {},
                _ = socket_loop(socket, &c.room, access) => {},
            }
            drop(c);
        }))
}

async fn close(ws: &mut WebSocket, code: u16) {
    let frame = CloseFrame {
        code,
        reason: "".into(),
    };
    let _ = timeout(
        Duration::from_millis(100),
        ws.send(Message::Close(Some(frame))),
    )
    .await;
}

async fn socket_loop(mut socket: WebSocket, room: &Room, access: Access) {
    let Ok(access) = room.attach(access).await else {
        close(&mut socket, 1008).await;
        return;
    };
    let Some(mut revoked) = access.closed.clone() else {
        return;
    };
    let mut calls = JoinSet::<Reply>::new();
    loop {
        tokio::select! {
            biased;
            _ = revoked.changed() => {
                close(&mut socket, 1008).await;
                return;
            }
            Some(result) = calls.join_next(), if !calls.is_empty() => {
                let Ok(reply) = result else { return };
                if access.principal.expires <= em_clock::wall() {
                    close(&mut socket, 1008).await;
                    return;
                }
                // A blocked write must not delay revocation. Drop the stream
                // if a frame was only partially written.
                tokio::select! {
                    biased;
                    _ = revoked.changed() => return,
                    sent = timeout(IO, socket.send(Message::Text(reply.body.into()))) => {
                        if !matches!(sent, Ok(Ok(()))) { return; }
                    }
                }
            }
            incoming = socket.recv(), if calls.len() < IN_FLIGHT => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        calls.spawn(room.dispatch(&access, text.as_bytes()));
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {},
                    Some(Ok(Message::Binary(_))) => {
                        close(&mut socket, 1003).await;
                        return;
                    }
                    Some(Err(_)) => {
                        close(&mut socket, 1009).await;
                        return;
                    }
                    _ => return,
                }
            }
        }
    }
}

/// Serve a dedicated room on an already bound loopback socket. Dropping the
/// future stops accepting connections and signals upgraded sockets to close.
/// The embedding application chooses its rustls provider. The server fixes
/// the protocol version and does not inherit process-global TLS options.
pub async fn serve(
    listener: TcpListener,
    room: Room,
    provider: Arc<rustls::crypto::CryptoProvider>,
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> io::Result<()> {
    if !listener.local_addr()?.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "loopback only",
        ));
    }
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(io::Error::other)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let tls = TlsAcceptor::from(Arc::new(config));
    let limit = Arc::new(Semaphore::new(CONNECTIONS));
    let (stop, _) = watch::channel(());
    let mut app = Router::new()
        .route("/healthz", get(|| async { StatusCode::OK }))
        .route("/readyz", get(ready))
        .route("/v0.3/capabilities", get(capabilities))
        .route("/v0.3/rooms/{room}/rpc", post(rpc))
        .route("/v0.3/rooms/{room}/ws", get(upgrade));
    if room.leased {
        app = app
            .route("/v0.3/rooms/{room}/participants", post(control))
            .route("/v0.3/rooms/{room}/sessions/{session}/evict", post(control))
            .route("/v0.3/rooms/{room}/reconciliation", post(control));
    }
    loop {
        let (socket, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            continue;
        }
        let Ok(permit) = limit.clone().try_acquire_owned() else {
            continue;
        };
        let mut shutdown = stop.subscribe();
        let service = app.clone().with_state::<()>(Connection {
            room: room.clone(),
            shutdown: shutdown.clone(),
            _permit: Arc::new(permit),
        });
        let acceptor = tls.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = shutdown.changed() => {},
                _ = async move {
                    let Ok(Ok(stream)) = timeout(IO, acceptor.accept(socket)).await else { return };
                    let http = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(IO)
                        .max_buf_size(32 * 1024)
                        .serve_connection(TokioIo::new(stream), TowerToHyperService::new(service))
                        .with_upgrades();
                    let _ = timeout(Duration::from_secs(60), http).await;
                } => {}
            }
        });
    }
}
