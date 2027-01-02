//! Real TLS sockets on loopback, private test root, no external network.
use super::*;
use em_broker::Point;
use futures_util::{SinkExt, StreamExt};
use std::{
    fs,
    net::SocketAddr,
    os::unix::fs::DirBuilderExt,
    process::Command,
    sync::{Arc, OnceLock},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    client::TlsStream,
    rustls::{
        ClientConfig, ProtocolVersion, RootCertStore,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{
        Message,
        client::IntoClientRequest,
        protocol::frame::{
            Frame,
            coding::{CloseCode, Data, OpCode},
        },
    },
};

type Socket = WebSocketStream<TlsStream<TcpStream>>;
const RPC: &str = "/v0.3/rooms/room_a/rpc";
const DEADLINE: Duration = Duration::from_secs(4);

// Test credentials are generated once per test process and never checked in.
#[expect(
    deprecated,
    reason = "Use the existing locked ring provider for the test peers only"
)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn identity() -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
    static IDENTITY: OnceLock<(CertificateDer<'static>, PrivateKeyDer<'static>)> = OnceLock::new();
    let (cert, key) = IDENTITY.get_or_init(|| {
        let dir = std::env::temp_dir().join(em_protocol::new_id("em-loopback-"));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let config = "[req]
prompt=no
distinguished_name=dn
x509_extensions=leaf
[dn]
CN=localhost
[leaf]
subjectAltName=DNS:localhost
basicConstraints=critical,CA:FALSE
";
        fs::write(dir.join("config"), config).unwrap();
        let result = Command::new("openssl")
            .current_dir(&dir)
            .args([
                "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "key.pem", "-days",
                "1", "-config", "config", "-outform", "DER",
            ])
            .output()
            .unwrap();
        let key = PrivateKeyDer::from_pem_file(dir.join("key.pem"));
        fs::remove_dir_all(dir).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        (CertificateDer::from(result.stdout), key.unwrap())
    });
    (cert.clone(), key.clone_key())
}

struct Server {
    address: SocketAddr,
    connector: TlsConnector,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    room: Room,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    async fn start(room: Room) -> Self {
        Self::listen(room, None).await
    }
    async fn listen(room: Room, managed: Option<LocalRoomStore>) -> Self {
        let (cert, key) = identity();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(cert.clone()).unwrap();
        let config = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let connector = TlsConnector::from(Arc::new(config));
        let task = match managed {
            Some(store) => tokio::spawn(serve_store(listener, store, provider(), vec![cert], key)),
            None => tokio::spawn(serve(listener, room.clone(), provider(), vec![cert], key)),
        };
        Self {
            address,
            connector,
            task,
            room,
        }
    }

    async fn connect(&self) -> TlsStream<TcpStream> {
        let tcp = TcpStream::connect(self.address).await.unwrap();
        let tls = timeout(
            DEADLINE,
            self.connector.connect("localhost".try_into().unwrap(), tcp),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            tls.get_ref().1.protocol_version(),
            Some(ProtocolVersion::TLSv1_3)
        );
        tls
    }

    async fn http(&self, path: &str, token: &str, body: &str) -> (u16, Value) {
        self.http_header(path, token, body, "").await
    }
    async fn http_header(&self, path: &str, token: &str, body: &str, extra: &str) -> (u16, Value) {
        let mut conn = self.connect().await;
        let method = if body.is_empty() { "GET" } else { "POST" };
        let auth = if token.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {token}\r\n")
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        conn.write_all(request.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        timeout(DEADLINE, conn.read_to_end(&mut out))
            .await
            .unwrap()
            .unwrap();
        let response = String::from_utf8(out).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        (
            status,
            if body.is_empty() {
                Value::Null
            } else {
                serde_json::from_str(body).unwrap()
            },
        )
    }

    async fn ws(&self, token: &str) -> Result<Socket, u16> {
        let mut request = "wss://localhost/v0.3/rooms/room_a/ws"
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Authorization", format!("Bearer {token}").parse().unwrap());
        match timeout(DEADLINE, client_async(request, self.connect().await))
            .await
            .unwrap()
        {
            Ok((s, _)) => Ok(s),
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) => Err(r.status().as_u16()),
            Err(e) => panic!("{e}"),
        }
    }

    // Wait for actual registration rather than depending on network timing.
    async fn waiting(&self) {
        timeout(DEADLINE, async {
            while self
                .room
                .run(|s| Ok(s.changes.receiver_count()))
                .await
                .unwrap()
                == 0
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
}

async fn write(ws: &mut Socket, text: String) {
    ws.send(Message::Text(text.into())).await.unwrap();
}
async fn read(ws: &mut Socket) -> Value {
    let msg = timeout(DEADLINE, ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    serde_json::from_str(msg.to_text().unwrap()).unwrap()
}
async fn closed(ws: &mut Socket, code: CloseCode) {
    let msg = timeout(Duration::from_secs(1), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        matches!(msg,Message::Close(Some(ref reason)) if reason.code==code),
        "{msg:?}"
    );
}
fn wait(id: u64, cursor: &Value) -> String {
    frame(
        id,
        "changes.wait",
        json!({"epoch":cursor["epoch"],"after_rev":cursor["rev"],"seconds":20}),
    )
}

#[tokio::test]
async fn probes_authentication_and_transport_parity() {
    let s = Server::start(fixture()).await;
    for route in ["/healthz", "/readyz"] {
        assert_eq!(s.http(route, "", "").await, (200, Value::Null));
    }
    let (code, caps) = s.http("/v0.3/capabilities", "", "").await;
    assert_eq!(code, 200);
    assert_eq!(caps["max_frame_bytes"], 262144);
    let q = frame(1, "participants.list", json!({}));
    for t in ["", "expired", "invalid"] {
        assert_eq!(s.http(RPC, t, &q).await.0, 401);
    }
    assert_eq!(s.ws("expired").await.err(), Some(401));
    assert_eq!(s.http("/v0.3/rooms/room_b/rpc", ALICE, &q).await.0, 403);
    let mut ws = s.ws(ALICE).await.unwrap();
    let mut task = ask();
    task["kind"] = json!("task");
    for (method, params, status) in [
        ("participants.list", json!({"include_reach":true}), 200),
        ("delivery.take", json!({}), 403),
        ("session.end", json!({}), 403),
        ("request.checked", json!({}), 403),
        ("message.send", task, 200),
        (
            "client.receipt",
            json!({"id":MESSAGE,"scope":{"name":"bob","project":ID}}),
            403,
        ),
        ("client.allow", json!({}), 200),
    ] {
        let request = frame(2, method, params);
        let (code, body) = s.http(RPC, ALICE, &request).await;
        assert_eq!(code, status);
        write(&mut ws, request).await;
        assert_eq!(read(&mut ws).await, body);
    }
}

#[tokio::test]
async fn question_reply_wait_and_reconnect_receipt() {
    let s = Server::start(fixture()).await;
    let mut ws = s.ws(ALICE).await.unwrap();
    let post = frame(1, "message.send", ask());
    assert_eq!(s.http(RPC, ALICE, &post).await.1["result"]["id"], MESSAGE);
    write(&mut ws, frame(2, "changes.wait", json!({}))).await;
    let cursor = read(&mut ws).await["result"].clone();
    write(&mut ws, wait(3, &cursor)).await;
    s.waiting().await;
    write(&mut ws, frame(4, "participants.list", json!({}))).await;
    assert_eq!(read(&mut ws).await["id"], 4);
    // The test worker uses the broker, with no remote session or delivery RPC.
    s.room
        .run(|state| {
            let who = state.broker.caller(&[(42, 7)]).unwrap();
            let Caller::Agent { session, .. } = &who else {
                panic!()
            };
            let now = state.now();
            let q = state
                .broker
                .take(session, Point::Idle, now)
                .unwrap()
                .unwrap();
            assert!(q.text.contains("Ready?"));
            state.broker.confirm(session, &q.receipt, now).unwrap();
            let reply = serde_json::from_value(json!({
                "kind":"reply",
                "reply_to":MESSAGE,
                "parts":[{"type":"text","text":"Ready."}]
            }))
            .unwrap();
            state.broker.send(&who, reply, now).unwrap();
            Ok(())
        })
        .await
        .unwrap();
    let hint = read(&mut ws).await;
    assert_eq!(hint["id"], 3);
    assert_eq!(hint["result"]["changed"], true);
    write(&mut ws, frame(5, "messages.list", json!({}))).await;
    let history = read(&mut ws).await;
    assert_eq!(
        history["result"]["messages"][1]["parts"][0]["text"],
        "Ready."
    );
    drop(ws);
    let mut fresh = s.ws(ALICE).await.unwrap();
    write(
        &mut fresh,
        frame(6, "client.receipt", json!({"id":MESSAGE})),
    )
    .await;
    assert_eq!(read(&mut fresh).await["result"]["message"]["id"], MESSAGE);
    assert_eq!(s.http(RPC, ALICE, &post).await.1["result"]["repeat"], true);
}

#[tokio::test]
async fn r09_and_r10_revoke_during_live_waits() {
    for member in [false, true] {
        let s = Server::start(fixture()).await;
        let mut ws = s.ws(ALICE).await.unwrap();
        let query = frame(1, "changes.wait", json!({}));
        let cursor = s.http(RPC, ALICE, &query).await.1["result"].clone();
        write(&mut ws, wait(2, &cursor)).await;
        s.waiting().await;
        let status = if member {
            s.room.revoke_member("alice".into()).await.unwrap();
            403
        } else {
            s.room.revoke_credential(key(ALICE)).await.unwrap();
            401
        };
        closed(&mut ws, CloseCode::Policy).await;
        for call in [
            query,
            frame(3, "message.send", ask()),
            frame(4, "delivery.take", json!({})),
        ] {
            assert_eq!(s.http(RPC, ALICE, &call).await.0, status);
        }
        assert_eq!(s.ws(ALICE).await.err(), Some(status));
        assert_eq!(
            s.http(RPC, BOB, &frame(5, "messages.list", json!({})))
                .await
                .1["result"]["messages"],
            json!([])
        );
    }
}

#[tokio::test]
async fn replacement_is_scoped_to_verified_host() {
    let s = Server::start(fixture()).await;
    let mut old = s.ws(ALICE).await.unwrap();
    let mut peer = s.ws(BOB).await.unwrap();
    let mut current = s.ws(ALICE).await.unwrap();
    closed(&mut old, CloseCode::Policy).await;
    for socket in [&mut peer, &mut current] {
        write(socket, frame(1, "participants.list", json!({}))).await;
        assert_eq!(read(socket).await["result"][0]["name"], "reviewer");
    }
}

async fn fragments(ws: &mut Socket, bytes: &[u8]) {
    let middle = bytes.len() / 2;
    for (kind, chunk, last) in [
        (Data::Text, &bytes[..middle], false),
        (Data::Continue, &bytes[middle..], true),
    ] {
        ws.send(Message::Frame(Frame::message(
            chunk.to_owned(),
            OpCode::Data(kind),
            last,
        )))
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn aggregate_limits_apply_on_both_transports() {
    let s = Server::start(fixture()).await;
    let mut ws = s.ws(ALICE).await.unwrap();
    let mut text = frame(1, "message.send", ask());
    text.push_str(&" ".repeat(crate::rpc::MAX_REQUEST - text.len()));
    fragments(&mut ws, text.as_bytes()).await;
    assert_eq!(read(&mut ws).await["result"]["id"], MESSAGE);
    assert_eq!(s.http(RPC, ALICE, &text).await.0, 200);
    text.push(' ');
    assert_eq!(s.http(RPC, ALICE, &text).await.0, 413);
    fragments(&mut ws, text.as_bytes()).await;
    closed(&mut ws, CloseCode::Size).await;
}

#[tokio::test]
async fn revoking_an_http_long_poll_does_not_return_a_cursor() {
    let server = Server::start(fixture()).await;
    let initial = server
        .http(RPC, ALICE, &frame(1, "changes.wait", json!({})))
        .await;
    let query = wait(2, &initial.1["result"]);
    let ((status, body), ()) = tokio::join!(server.http(RPC, ALICE, &query), async {
        server.waiting().await;
        server.room.revoke_member("alice".to_owned()).await.unwrap();
    });
    assert_eq!(status, 403);
    assert_eq!(body["error"]["data"]["name"], "denied");
    assert!(body.get("result").is_none());
}

#[tokio::test]
async fn r17_burst_coalesces_and_preserves_correlated_replies() {
    let s = Server::start(fixture()).await;
    let mut ws = s.ws(READ).await.unwrap();
    let initial = s
        .http(RPC, READ, &frame(1, "changes.wait", json!({})))
        .await;
    let cursor = &initial.1["result"];
    let slots = crate::transport::IN_FLIGHT;
    for id in 0..slots + 1 {
        write(&mut ws, wait(id as u64, cursor)).await;
    }
    timeout(DEADLINE, async {
        while s
            .room
            .run(|s| Ok(s.changes.receiver_count()))
            .await
            .unwrap()
            != slots
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let latest = s
        .room
        .run(|s| {
            let from = Caller::History {
                name: "alice".into(),
                project: ID.into(),
            };
            for i in 0..16 {
                let draft = note(format!("Note {i}"));
                s.broker.send(&from, draft, s.now()).unwrap();
            }
            Ok(s.broker.revision().unwrap())
        })
        .await
        .unwrap();
    assert!(latest > cursor["rev"].as_i64().unwrap() + 1);
    let mut ids = std::collections::BTreeSet::new();
    for _ in 0..slots + 1 {
        let r = read(&mut ws).await;
        assert_eq!(r["result"]["rev"], latest);
        assert!(ids.insert(r["id"].as_u64().unwrap()));
    }
    assert_eq!(ids, (0..=slots as u64).collect());
}

#[tokio::test]
async fn r17_stalled_reader_is_disconnected_without_blocking_the_room() {
    let b = store();
    let sender = Caller::History {
        name: "alice".into(),
        project: ID.into(),
    };
    for i in 0..6 {
        let row = note(format!("{i}{}", "🌿".repeat(7500)));
        b.send(&sender, row, em_clock::wall().as_secs() as i64)
            .unwrap();
    }
    let s = Server::start(configured(b)).await;
    let tcp = tokio::net::TcpSocket::new_v4().unwrap();
    tcp.set_recv_buffer_size(4096).unwrap();
    let stream = s
        .connector
        .connect(
            "localhost".try_into().unwrap(),
            tcp.connect(s.address).await.unwrap(),
        )
        .await
        .unwrap();
    let mut request = "wss://localhost/v0.3/rooms/room_a/ws"
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Authorization", format!("Bearer {READ}").parse().unwrap());
    let (mut slow, _) = client_async(request, stream).await.unwrap();
    write(&mut slow, frame(0, "participants.list", json!({}))).await;
    assert_eq!(read(&mut slow).await["id"], 0);
    assert_eq!(s.room.run(|s| Ok(s.socket_count())).await.unwrap(), 1);
    // About 23 MB of replies requested. Stop reading before the first one.
    for id in 1..=128 {
        write(&mut slow, frame(id, "messages.list", json!({}))).await;
    }
    assert_eq!(
        s.http(RPC, BOB, &frame(1, "participants.list", json!({})))
            .await
            .0,
        200
    );
    timeout(Duration::from_secs(12), async {
        while s.room.run(|s| Ok(s.socket_count())).await.unwrap() > 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("stalled socket held a slot");
    drop(slow);
}

#[tokio::test]
async fn a_tls12_only_client_cannot_connect() {
    let s = Server::start(fixture()).await;
    let mut roots = RootCertStore::empty();
    roots.add(identity().0).unwrap();
    let config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let tcp = TcpStream::connect(s.address).await.unwrap();
    assert!(
        timeout(
            DEADLINE,
            TlsConnector::from(Arc::new(config)).connect("localhost".try_into().unwrap(), tcp)
        )
        .await
        .unwrap()
        .is_err()
    );
    assert_eq!(s.http("/readyz", "", "").await.0, 200);
}

mod leases;
