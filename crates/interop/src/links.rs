//! Real transports. Each link moves one codec's frames between two ends over a socket or a child process.
use crate::codec::*;
use em_protocol::*;
use anyhow::{Context, Result, bail};
use axum::{Router, body::{Body, Bytes}, extract::{Query, State, WebSocketUpgrade, ws}, http::HeaderMap, response::{IntoResponse, Response}, routing::{any, get, post}};
use futures::{FutureExt, SinkExt, StreamExt, future::BoxFuture};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader}, net::{TcpListener, UnixListener, UnixStream}, sync::{Mutex, Notify, mpsc::{UnboundedReceiver as Rx, UnboundedSender as Tx, unbounded_channel}}};

type SendFn = Arc<dyn Fn(Vec<u8>) -> BoxFuture<'static, Result<()>> + Send + Sync>;
pub struct Link { pub name: &'static str, pub codec: Arc<dyn Codec>, rx_codec: Arc<dyn Codec>, tx: SendFn, rx: Mutex<(Rx<Vec<u8>>, Blobs)> }
impl Link {
    fn new<F, Fut>(name: &'static str, codec: Arc<dyn Codec>, rx: Rx<Vec<u8>>, f: F) -> Link
    where F: Fn(Vec<u8>) -> Fut + Send + Sync + 'static, Fut: Future<Output = Result<()>> + Send + 'static {
        Link { name, rx_codec: codec.clone(), codec, tx: Arc::new(move |b| f(b).boxed()), rx: Mutex::new((rx, Blobs::default())) }
    }
    pub async fn send(&self, m: &Message, b: &Blobs) -> Result<()> { (self.tx)(self.codec.encode(m, b)?).await }
    /// Receives with a blob store of its own, so attached bytes must really have travelled.
    pub async fn recv(&self) -> Result<Message> { Ok(self.recv_with_blobs().await?.0) }
    pub async fn recv_with_blobs(&self) -> Result<(Message, Blobs)> {
        let mut g = self.rx.lock().await;
        let (rx, _) = &mut *g;
        let w = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.context("nothing arrived in 10 s")?.context("link closed")?;
        let mut blobs = Blobs::default();
        Ok((self.rx_codec.read(&w, &mut blobs)?, blobs))
    }
    pub async fn quiet(&self) -> bool { tokio::time::timeout(Duration::from_millis(300), self.rx.lock().await.0.recv()).await.is_err() }
}

async fn serve(r: Router) -> Result<String> {
    let l = TcpListener::bind("127.0.0.1:0").await?;
    let a = l.local_addr()?;
    tokio::spawn(async move { axum::serve(l, r).await });
    Ok(format!("127.0.0.1:{}", a.port()))
}

const SECRET: &[u8] = b"test-only";
pub fn sign(b: &[u8]) -> String { let mut m = Hmac::<sha2::Sha256>::new_from_slice(SECRET).unwrap(); m.update(b); format!("sha256={}", hex::encode(m.finalize().into_bytes())) }

/// One POST per message: em over HTTP, webhooks, A2A and CloudEvents differ in headers and reply.
pub async fn http(name: &'static str, codec: Arc<dyn Codec>, ctype: &'static str) -> Result<(Link, String)> {
    let (tx, rx) = unbounded_channel::<Vec<u8>>();
    let signed = name == "webhook";
    let h = move |head: HeaderMap, body: Bytes| { let tx = tx.clone(); async move {
        if head.get("content-type").and_then(|x| x.to_str().ok()) != Some(ctype) { return (axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE, String::new()); }
        if signed && head.get("x-em-signature").and_then(|x| x.to_str().ok()) != Some(&sign(&body)) { return (axum::http::StatusCode::UNAUTHORIZED, String::new()); }
        let reply = if name == "a2a" {
            let v: Value = serde_json::from_slice(&body).unwrap_or_default();
            json!({"jsonrpc":"2.0","id":v["id"],"result":{"task":{"id":v["params"]["message"]["messageId"],"contextId":v["params"]["message"]["contextId"],"status":{"state":"TASK_STATE_SUBMITTED"}}}}).to_string()
        } else { "{}".into() };
        let _ = tx.send(body.to_vec());
        (axum::http::StatusCode::OK, reply)
    }};
    let url = format!("http://{}/", serve(Router::new().route("/", post(h))).await?);
    let (c, u) = (reqwest::Client::new(), url.clone());
    Ok((Link::new(name, codec, rx, move |b| { let (c, u) = (c.clone(), u.clone()); async move {
        let r = c.post(u).header("content-type", ctype).header("x-em-signature", sign(&b)).header("a2a-version", "1.0").body(b).send().await?;
        if !r.status().is_success() { bail!("status {}", r.status()); }
        Ok(())
    }}), url))
}

#[derive(Default)]
pub struct Log { pub items: Mutex<Vec<(u64, Vec<u8>)>>, bell: Notify }
impl Log {
    pub async fn push(&self, b: Vec<u8>) { let mut g = self.items.lock().await; let n = g.last().map_or(1, |x| x.0 + 1); g.push((n, b)); drop(g); self.bell.notify_waiters(); }
}
async fn events(State(log): State<Arc<Log>>, Query(q): Query<HashMap<String, u64>>) -> Response {
    let mut at = q.get("after_seq").copied().unwrap_or(0);
    let s = async_stream::stream! {
        if log.items.lock().await.first().is_some_and(|f| f.0 > at + 1) { yield Ok::<_, std::io::Error>(Bytes::from("event: truncated\ndata: {\"truncated\":true}\n\n")); }
        loop {
            let bell = log.bell.notified(); tokio::pin!(bell); bell.as_mut().enable();
            let new: Vec<_> = log.items.lock().await.iter().filter(|x| x.0 > at).cloned().collect();
            if new.is_empty() { bell.await; continue; }
            for (n, b) in new { at = n; yield Ok(Bytes::from([format!("id: {n}\ndata: ").as_bytes(), &b, b"\n\n"].concat())); }
        }
    };
    ([("content-type", "text/event-stream")], Body::from_stream(s)).into_response()
}
pub async fn sse_server(log: Arc<Log>) -> Result<String> { Ok(format!("http://{}/events", serve(Router::new().route("/events", get(events)).with_state(log)).await?)) }
/// Yields (id, event, data). Splits on bytes, since a chunk may end inside a character.
pub async fn sse_client(url: String, after: u64) -> Result<Rx<(u64, String, Vec<u8>)>> {
    let mut body = reqwest::Client::new().get(format!("{url}?after_seq={after}")).send().await?.bytes_stream();
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move {
        let mut buf = vec![];
        while let Some(Ok(c)) = body.next().await {
            buf.extend_from_slice(&c);
            while let Some(p) = buf.windows(2).position(|w| w == b"\n\n") {
                let ev: Vec<u8> = buf.drain(..p + 2).collect();
                let (mut id, mut kind, mut data) = (0, "message".to_string(), vec![]);
                for l in ev.split(|b| *b == b'\n') {
                    if let Some(x) = l.strip_prefix(b"id: ") { id = String::from_utf8_lossy(x).parse().unwrap_or(0) }
                    if let Some(x) = l.strip_prefix(b"event: ") { kind = String::from_utf8_lossy(x).into() }
                    if let Some(x) = l.strip_prefix(b"data: ") { data = x.to_vec() }
                }
                if tx.send((id, kind, data)).is_err() { return; }
            }
        }
    });
    Ok(rx)
}
pub async fn sse(name: &'static str, codec: Arc<dyn Codec>) -> Result<Link> {
    let log = Arc::new(Log::default());
    let mut ev = sse_client(sse_server(log.clone()).await?, 0).await?;
    let (tx, rx) = unbounded_channel();
    let agui = name == "ag-ui";
    tokio::spawn(async move {
        let mut run: Vec<Value> = vec![];
        while let Some((_, _, d)) = ev.recv().await {
            if !agui { let _ = tx.send(d); continue; }
            let v: Value = serde_json::from_slice(&d).unwrap();
            let end = v["type"] == "RUN_FINISHED";
            run.push(v);
            if end { let _ = tx.send(serde_json::to_vec(&std::mem::take(&mut run)).unwrap()); }
        }
    });
    let order = Arc::new(Mutex::new(()));
    Ok(Link::new(name, codec, rx, move |b| { let (log, order) = (log.clone(), order.clone()); async move {
        if !agui { log.push(b).await; return Ok(()); }
        let _one_run_at_a_time = order.lock().await;
        for e in serde_json::from_slice::<Vec<Value>>(&b)? { log.push(serde_json::to_vec(&e)?).await; }
        Ok(())
    }}))
}

pub async fn websocket() -> Result<Link> {
    let (tx, rx) = unbounded_channel::<Vec<u8>>();
    let h = move |up: WebSocketUpgrade| { let tx = tx.clone(); async move { up.on_upgrade(move |mut s| async move {
        while let Some(Ok(m)) = s.recv().await { if let ws::Message::Text(t) = m { let _ = tx.send(t.as_bytes().to_vec()); } }
    }) }};
    let (s, _) = tokio_tungstenite::connect_async(format!("ws://{}/", serve(Router::new().route("/", any(h))).await?)).await?;
    let (sink, stream) = s.split();
    tokio::spawn(stream.for_each(|_| async {}));
    let sink = Arc::new(Mutex::new(sink));
    Ok(Link::new("websocket", Arc::new(EmJson), rx, move |b| { let s = sink.clone(); async move {
        Ok(s.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(String::from_utf8(b)?.into())).await?)
    }}))
}

pub async fn unix() -> Result<Link> {
    let path = std::env::temp_dir().join(format!("em-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path)?;
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move { while let Ok((s, _)) = l.accept().await { let tx = tx.clone(); tokio::spawn(async move {
        let mut lines = BufReader::new(s).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            let v: Value = serde_json::from_str(&l).unwrap();
            if v["method"] == "message.send" { let _ = tx.send(serde_json::to_vec(&v["params"]).unwrap()); }
        }
    }); }});
    let s = Arc::new(Mutex::new(UnixStream::connect(&path).await?));
    let _ = std::fs::remove_file(&path);
    Ok(Link::new("unix", Arc::new(EmJson), rx, move |b| { let s = s.clone(); async move {
        let l = [br#"{"jsonrpc":"2.0","id":1,"method":"message.send","params":"#.as_slice(), &b, b"}\n"].concat();
        Ok(s.lock().await.write_all(&l).await?)
    }}))
}

struct GrpcEnd(Tx<Vec<u8>>);
#[tonic::async_trait]
impl pb::em_server::Em for GrpcEnd {
    async fn send(&self, r: tonic::Request<pb::Message>) -> Result<tonic::Response<pb::Ack>, tonic::Status> {
        let m = r.into_inner();
        let id = m.id.clone();
        let _ = self.0.send(prost::Message::encode_to_vec(&m));
        Ok(tonic::Response::new(pb::Ack { id }))
    }
}
pub async fn grpc() -> Result<Link> {
    let (tx, rx) = unbounded_channel();
    let l = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", l.local_addr()?);
    tokio::spawn(tonic::transport::Server::builder().add_service(pb::em_server::EmServer::new(GrpcEnd(tx))).serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(l)));
    let c = pb::em_client::EmClient::connect(url).await?;
    Ok(Link::new("grpc", Arc::new(Proto), rx, move |b| { let mut c = c.clone(); async move {
        c.send(<pb::Message as prost::Message>::decode(b.as_slice())?).await?;
        Ok(())
    }}))
}

/// The hub is an MCP server; the agent takes messages by calling the `em_inbox` tool.
pub async fn mcp() -> Result<Link> {
    let (qtx, qrx) = unbounded_channel::<Vec<u8>>();
    let q = Arc::new(Mutex::new(qrx));
    let h = move |body: Bytes| { let q = q.clone(); async move {
        let r: Value = serde_json::from_slice(&body).unwrap();
        let next = tokio::time::timeout(Duration::from_millis(500), async { q.lock().await.recv().await }).await.ok().flatten();
        let mut v: Value = match next { Some(b) => serde_json::from_slice(&b).unwrap(), None => json!({"jsonrpc":"2.0","result":{"resultType":"complete","content":[]}}) };
        v["id"] = r["id"].clone();
        ([("content-type", "application/json")], v.to_string())
    }};
    let url = format!("http://{}/mcp", serve(Router::new().route("/mcp", post(h))).await?);
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move {
        let c = reqwest::Client::new();
        for id in 1u64.. {
            let Ok(r) = c.post(&url).header("content-type", "application/json").header("accept", "application/json, text/event-stream").header("mcp-protocol-version", "2026-07-28").header("mcp-method", "tools/call").header("mcp-name", "em_inbox").body(mcp_call(id).to_string()).send().await else { return };
            let Ok(b) = r.bytes().await else { return };
            let v: Value = serde_json::from_slice(&b).unwrap();
            if v["result"]["content"].as_array().is_some_and(|c| !c.is_empty()) && tx.send(b.to_vec()).is_err() { return; }
        }
    });
    Ok(Link::new("mcp", Arc::new(Mcp), rx, move |b| { let q = qtx.clone(); async move { Ok(q.send(b)?) } }))
}
pub fn mcp_call(id: u64) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"em_inbox","arguments":{},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}})
}

/// The other end is a separate process. It decodes the frame itself and answers with what it understood.
pub async fn child(name: &'static str, codec: Arc<dyn Codec>) -> Result<Link> {
    let mut p = tokio::process::Command::new(std::env::current_exe()?); p.args(["peer", name]);
    talk(name, codec, p).await
}
/// The same other end, started through SSH: the real `ssh` and the real `sshd`, with keys made for this run. The server is
/// started for one connection on this computer and ends with it. Nothing of the person's own `~/.ssh` is read or written.
async fn ssh() -> Result<Link> {
    let d = std::env::temp_dir().join(format!("em-ssh-{}", std::process::id())); std::fs::create_dir_all(&d)?;
    std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    let f = |n: &str| d.join(n).display().to_string();
    for k in ["host", "user"] { if !std::process::Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "em-test", "-f", &f(k)]).status()?.success() { bail!("ssh-keygen"); } }
    std::fs::copy(f("user.pub"), f("allowed"))?;
    std::fs::write(f("known"), format!("em-test {}", std::fs::read_to_string(f("host.pub"))?))?;
    std::fs::write(f("sshd_config"), format!("HostKey {}\nAuthorizedKeysFile {}\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPidFile none\n", f("host"), f("allowed")))?;
    let me = String::from_utf8(std::process::Command::new("id").arg("-un").output()?.stdout)?;
    let l = TcpListener::bind("127.0.0.1:0").await?; let port = l.local_addr()?.port().to_string(); let conf = f("sshd_config");
    tokio::spawn(async move {
        let r: Result<()> = async {
            let s = l.accept().await?.0.into_std()?; s.set_nonblocking(false)?; let io = |s: std::net::TcpStream| std::process::Stdio::from(std::os::fd::OwnedFd::from(s));
            tokio::process::Command::new("/usr/sbin/sshd").args(["-i", "-f", &conf]).stdin(io(s.try_clone()?)).stdout(io(s)).spawn()?.wait().await?; Ok(())
        }.await;
        if let Err(e) = r { eprintln!("sshd: {e:#}"); }
    });
    let mut p = tokio::process::Command::new("ssh");
    p.args(["-F", "/dev/null", "-T", "-p", &port, "-i", &f("user"), "-l", me.trim()]);
    for o in ["BatchMode=yes", "IdentitiesOnly=yes", "IdentityAgent=none", "StrictHostKeyChecking=yes", "GlobalKnownHostsFile=/dev/null", "LogLevel=ERROR", "HostKeyAlias=em-test", &format!("UserKnownHostsFile={}", f("known"))] { p.args(["-o", o]); }
    p.args(["127.0.0.1", &format!("'{}' peer ssh", std::env::current_exe()?.display())]);
    let l = talk("ssh", Arc::new(EmJson), p).await?;
    l.send(&hello(), &Blobs::default()).await.context("ssh")?; l.recv().await?;
    std::fs::remove_dir_all(&d)?; // the connection stands, and the keys are not needed again
    Ok(l)
}
fn hello() -> Message { serde_json::from_value(json!({"v":VERSION,"id":"msg_HELLO0000001","seq":1,"thread":"thr_HELLO0000001","from":"agent-1","to":["agent-2"],"kind":"inform","parts":[{"type":"text","text":"hello"}],"hops":0,"created_at":"2026-12-26T12:00:00Z"})).unwrap() }
/// A message is a file. It is sent into one folder and moved into another when it is whole; the receiver looks only there, takes the files in the
/// order of their names and deletes what it has read. With one folder, a listing failed now and then because a file was renamed meanwhile. The server and the client are libraries, both by others.
async fn ftp() -> Result<Link> {
    use suppaftp::{tokio::AsyncFtpStream, types::FileType};
    let d = ftp_folder(); for x in ["sending", "inbox"] { std::fs::create_dir_all(d.join(x))?; }
    let l = TcpListener::bind("127.0.0.1:0").await?; let addr = l.local_addr()?; let root = d.clone();
    let s = libunftp::ServerBuilder::new(Box::new(move || unftp_sbe_fs::Filesystem::new(root.clone()).expect("the folder of the FTP server"))).build()?;
    tokio::spawn(async move { if let Err(e) = s.listen_with_listener(l).await { eprintln!("ftp server: {e}"); } });
    let mk = || async move { let mut c = AsyncFtpStream::connect(addr).await?; c.login("anonymous", "em").await?; c.transfer_type(FileType::Binary).await?; anyhow::Ok(c) };
    let (put, mut get) = (Arc::new(Mutex::new((mk().await?, 0u64))), mk().await?);
    get.cwd("inbox").await?;
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move {
        let r: Result<()> = async { loop {
            let mut names = get.nlst(None).await?; names.sort();
            if names.is_empty() { tokio::time::sleep(Duration::from_millis(50)).await; } // each look is a connection of its own
            for n in names {
                let mut s = get.retr_as_stream(&n).await?; let mut b = vec![]; s.read_to_end(&mut b).await?; s.finish().await?;
                get.rm(&n).await?;
                if tx.send(b).is_err() { return Ok(()); }
            }
        } }.await;
        if let Err(e) = r { eprintln!("ftp receiver: {e:#}"); }
    });
    Ok(Link::new("ftp", Arc::new(EmJson), rx, move |b| { let put = put.clone(); async move {
        let mut g = put.lock().await; g.1 += 1; let n = format!("{:010}.json", g.1);
        g.0.put_file(format!("sending/{n}"), &mut b.as_slice()).await?;
        Ok(g.0.rename(format!("sending/{n}"), format!("inbox/{n}")).await?)
    }}))
}
fn ftp_folder() -> std::path::PathBuf { std::env::temp_dir().join(format!("em-ftp-{}", std::process::id())) }
/// At the end of the run.
pub fn tidy() { let _ = std::fs::remove_dir_all(ftp_folder()); }
async fn talk(name: &'static str, codec: Arc<dyn Codec>, mut p: tokio::process::Command) -> Result<Link> {
    let mut p = p.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).kill_on_drop(true).spawn()?;
    let (i, o) = (p.stdin.take().unwrap(), BufReader::new(p.stdout.take().unwrap()));
    let io = Arc::new(Mutex::new((p, i, o, 0u64)));
    async fn call(g: &mut (tokio::process::Child, tokio::process::ChildStdin, BufReader<tokio::process::ChildStdout>, u64), mut v: Value) -> Result<Value> {
        g.3 += 1;
        v["id"] = json!(g.3);
        g.1.write_all(format!("{v}\n").as_bytes()).await?;
        let mut l = String::new();
        g.2.read_line(&mut l).await?;
        let r: Value = serde_json::from_str(&l).context("peer died")?;
        if r["id"] != g.3 || r.get("error").is_some() { bail!("peer: {}", r["error"]); }
        Ok(r["result"].clone())
    }
    let mut session = Value::Null;
    if name == "acp" {
        let mut g = io.lock().await;
        call(&mut g, json!({"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}})).await?;
        session = call(&mut g, json!({"jsonrpc":"2.0","method":"session/new","params":{"cwd":"/","mcpServers":[]}})).await?["sessionId"].clone();
    }
    let (tx, rx) = unbounded_channel();
    let mut l = Link::new(name, codec, rx, move |b| { let (io, tx, session) = (io.clone(), tx.clone(), session.clone()); async move {
        let mut v: Value = serde_json::from_slice(&b)?;
        if session.is_null() { v = json!({"jsonrpc":"2.0","method":"message.send","params":v}); } else { v["params"]["sessionId"] = session; }
        let r = call(&mut *io.lock().await, v).await?;
        Ok(tx.send(serde_json::to_vec(&r["_meta"][META])?)?)
    }});
    l.rx_codec = Arc::new(EmJson);
    Ok(l)
}
pub fn peer(name: &str) -> Result<()> {
    use std::io::Write;
    let mut blobs = Blobs::default();
    for l in std::io::stdin().lines() {
        let l = l?;
        let v: Value = serde_json::from_str(&l)?;
        let seen = |r: Result<Message>| match r { Ok(m) => json!({"result":{"stopReason":"end_turn","_meta":{META:m}}}), Err(e) => json!({"error":{"code":-32602,"message":e.to_string()}}) };
        let mut out = match (name, v["method"].as_str().unwrap_or("")) {
            ("acp", "initialize") => json!({"result":{"protocolVersion":1,"agentCapabilities":{"promptCapabilities":{"embeddedContext":true}}}}),
            ("acp", "session/new") => json!({"result":{"sessionId":"sess_1"}}),
            ("acp", "session/prompt") => seen(Acp.read(l.as_bytes(), &mut blobs)),
            (_, "message.send") => seen(EmJson.read(&serde_json::to_vec(&v["params"])?, &mut blobs)),
            _ => json!({"error":{"code":-32601,"message":"method"}}),
        };
        out["jsonrpc"] = json!("2.0");
        out["id"] = v["id"].clone();
        println!("{out}");
        std::io::stdout().flush()?;
    }
    Ok(())
}

pub async fn mqtt() -> Result<Link> {
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let cfg: rumqttd::Config = toml::from_str(&format!(r#"
id = 0
[router]
id = 0
max_connections = 10
max_outgoing_packet_count = 200
max_segment_size = 104857600
max_segment_count = 10
[v4.1]
name = "v4-1"
listen = "127.0.0.1:{port}"
next_connection_delay_ms = 1
[v4.1.connections]
connection_timeout_ms = 60000
max_payload_size = 2000000
max_inflight_count = 100
dynamic_filters = true
"#))?;
    std::thread::spawn(move || rumqttd::Broker::new(cfg).start());
    for _ in 0..100 { if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() { break; } tokio::time::sleep(Duration::from_millis(20)).await; }
    use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
    let mk = |id: &str| { let mut o = MqttOptions::new(id, "127.0.0.1", port); o.set_max_packet_size(2_000_000, 2_000_000); AsyncClient::new(o, 100) };
    let ((sub, mut se), (publ, mut pe)) = (mk("em-sub"), mk("em-pub"));
    let (tx, rx) = unbounded_channel();
    let ready = Arc::new(Notify::new());
    sub.subscribe("em/#", QoS::AtLeastOnce).await?;
    let r = ready.clone();
    tokio::spawn(async move { let _keep = sub; loop { match se.poll().await {
        Ok(Event::Incoming(Packet::SubAck(_))) => r.notify_one(),
        Ok(Event::Incoming(Packet::Publish(p))) => { let _ = tx.send(p.payload.to_vec()); }
        Ok(_) => {} Err(e) => { eprintln!("mqtt subscriber: {e}"); return; }
    }}});
    tokio::spawn(async move { loop { if let Err(e) = pe.poll().await { eprintln!("mqtt publisher: {e}"); return; } } });
    tokio::time::timeout(Duration::from_secs(5), ready.notified()).await.context("mqtt subscribe")?;
    Ok(Link::new("mqtt", Arc::new(EmJson), rx, move |b| { let c = publ.clone(); async move { Ok(c.publish("em/inbox", QoS::AtLeastOnce, false, b).await?) } }))
}

async fn nats(addr: &str) -> Result<Link> {
    use async_nats::jetstream::{self, consumer::{AckPolicy, pull}, stream};
    let js = jetstream::new(async_nats::connect(addr).await?);
    let name = format!("em-{}", std::process::id());
    let st = js.create_stream(stream::Config { name: name.clone(), subjects: vec![format!("{name}.inbox")], storage: stream::StorageType::Memory, ..Default::default() }).await?;
    let mut ms = st.create_consumer(pull::Config { ack_policy: AckPolicy::Explicit, ..Default::default() }).await?.messages().await?;
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move { while let Some(Ok(m)) = ms.next().await { let _ = tx.send(m.payload.to_vec()); let _ = m.ack().await; } });
    Ok(Link::new("nats", Arc::new(EmJson), rx, move |b| { let (js, s) = (js.clone(), format!("{name}.inbox")); async move { js.publish(s, b.into()).await?.await?; Ok(()) } }))
}
async fn amqp(addr: &str) -> Result<Link> {
    use lapin::{BasicProperties, Connection, ConnectionProperties, options::*, types::FieldTable};
    let c = Arc::new(Connection::connect(addr, ConnectionProperties::default()).await?);
    let (p, s, q) = (c.create_channel().await?, c.create_channel().await?, format!("em-{}", std::process::id()));
    p.confirm_select(ConfirmSelectOptions::default()).await?;
    s.queue_declare(q.as_str().into(), QueueDeclareOptions { exclusive: true, ..Default::default() }, FieldTable::default()).await?;
    let mut ms = s.basic_consume(q.as_str().into(), "em".into(), BasicConsumeOptions::default(), FieldTable::default()).await?;
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move { let _keep = s; while let Some(Ok(m)) = ms.next().await { let _ = tx.send(m.data.to_vec()); let _ = m.ack(BasicAckOptions::default()).await; } });
    Ok(Link::new("amqp", Arc::new(EmJson), rx, move |b| { let (_c, p, q) = (c.clone(), p.clone(), q.clone()); async move {
        let r = p.basic_publish("".into(), q.as_str().into(), BasicPublishOptions { mandatory: true, ..Default::default() }, &b, BasicProperties::default()).await?.await?;
        if !r.is_ack() { bail!("not confirmed"); }
        Ok(())
    }}))
}
async fn kafka(addr: &str) -> Result<Link> {
    use rskafka::{client::{ClientBuilder, partition::{Compression, UnknownTopicHandling}}, record::Record};
    let c = ClientBuilder::new(vec![addr.into()]).build().await?;
    let topic = format!("em-{}", std::process::id());
    c.controller_client()?.create_topic(topic.as_str(), 1, 1, 5000).await?;
    let p = Arc::new(c.partition_client(topic, 0, UnknownTopicHandling::Retry).await?);
    let (tx, rx) = unbounded_channel();
    let r = p.clone();
    tokio::spawn(async move { let mut at = 0; loop { match r.fetch_records(at, 1..5_000_000, 500).await {
        Ok((v, _)) => for x in v { if x.offset >= at { at = x.offset + 1; let _ = tx.send(x.record.value.unwrap_or_default()); } },
        Err(e) => { eprintln!("kafka: {e}"); return; }
    }}});
    Ok(Link::new("kafka", Arc::new(EmJson), rx, move |b| { let p = p.clone(); async move {
        p.produce(vec![Record { key: None, value: Some(b), headers: Default::default(), timestamp: chrono::Utc::now() }], Compression::NoCompression).await?;
        Ok(())
    }}))
}

pub async fn all() -> Result<Vec<Arc<Link>>> {
    let mut brokers = vec![];
    // Real servers: `tests/brokers.sh up`, then EM_BROKERS=1.
    if std::env::var_os("EM_BROKERS").is_some() { brokers = vec![nats("127.0.0.1:14222").await?, amqp("amqp://guest:guest@127.0.0.1:15672/%2f").await?, kafka("127.0.0.1:19092").await?]; }
    Ok(vec![unix().await?, child("stdio", Arc::new(EmJson)).await?, http("http", Arc::new(EmJson), "application/json").await?.0, sse("sse", Arc::new(EmJson)).await?, websocket().await?, grpc().await?,
        http("webhook", Arc::new(EmJson), "application/json").await?.0, mqtt().await?, http("cloudevents", Arc::new(CloudEvents), "application/cloudevents+json").await?.0,
        mcp().await?, http("a2a", Arc::new(A2a), "application/json").await?.0, child("acp", Arc::new(Acp)).await?, sse("ag-ui", Arc::new(AgUi)).await?, ssh().await?, ftp().await?]
        .into_iter().chain(brokers).map(Arc::new).collect())
}

/// A plain HTTP endpoint for clients that know nothing about em: the body is the payload.
pub async fn plain_http_in() -> Result<(String, Mutex<Rx<(Message, Blobs)>>)> {
    let (tx, rx) = unbounded_channel();
    let n = Arc::new(std::sync::atomic::AtomicU64::new(1));
    let h = move |head: HeaderMap, body: Bytes| { let (tx, n) = (tx.clone(), n.clone()); async move {
        let n = n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = tx.send(ingest(n, head.get("content-type").and_then(|x| x.to_str().ok()).unwrap_or("application/octet-stream"), &body));
    }};
    Ok((format!("http://{}/in", serve(Router::new().route("/in", post(h))).await?), Mutex::new(rx)))
}
fn ingest(n: u64, ctype: &str, body: &[u8]) -> (Message, Blobs) {
    let mut b = Blobs::default();
    let make = |p: Part| Message { v: VERSION.into(), id: format!("msg_HTTP{n:010}"), seq: n, thread: format!("thr_HTTP{n:010}"), from: "http-gateway".into(), to: vec!["agent-2".into()], kind: Kind::Inform, parts: vec![p],
        reply_to: None, timing: Timing::Soon, expires_in_s: None, deliver_within_s: None, start_within_s: None, attempt: None, hops: 0, origin: Some(Origin { protocol: "http".into(), source: "http://127.0.0.1/in".into(), id: n.to_string() }), meta: Default::default(), created_at: "2026-12-21T12:00:00Z".into() };
    let typed = match ctype {
        "text/plain; charset=utf-8" => std::str::from_utf8(body).ok().map(|t| Part::Text { text: t.into() }),
        "application/json" => serde_json::from_slice(body).ok().map(|data| Part::Data { data, media_type: Some(ctype.into()) }),
        _ => None,
    };
    // Anything em cannot hold exactly as text or JSON is kept as bytes.
    if let Some(m) = typed.map(make) && m.validate().is_ok() { return (m, b); }
    let blob = Some(b.put(body.to_vec()));
    (make(Part::File { path: None, blob, media_type: Some(ctype.into()), lines: None }), b)
}
