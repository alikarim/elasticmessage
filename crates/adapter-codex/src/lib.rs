//! Codex: its own app-server, with the normal terminal interface attached. We are a second client that starts and steers turns.
use em_client::{Client, adapter::{Adapter, Launch, Start}, private_dir, private_file};
use anyhow::{Context, bail};
use serde_json::{Value, json};
use std::{collections::VecDeque, io::ErrorKind, os::unix::{net::UnixStream, process::CommandExt}, path::{Path, PathBuf}, process::{Child, Command, Stdio}, sync::mpsc, time::{Duration, Instant}};
use tungstenite::{Error, Message, WebSocket};

/// A tool result is cut to 10,000 tokens, and a token is at least one byte. What is put in as a turn is not cut.
const PAGE: &str = "9000";

pub struct Codex;
impl Adapter for Codex {
    fn name(&self) -> &'static str { "codex" }
    fn title(&self) -> &'static str { "Codex" }
    fn accepts(&self, args: &[String]) -> anyhow::Result<()> { accepts(args) }
    fn start(&self, c: &Client, l: &Launch) -> anyhow::Result<Start> {
        let (s, command) = start(c, l)?; let (c, p) = (c.clone(), s.sock.clone());
        std::thread::spawn(move || if let Err(e) = attend(&c, &p) { let _ = private_file(&c.home.join("run/adapter.log"), false).and_then(|mut f| std::io::Write::write_all(&mut f, e.to_string().as_bytes())); });
        Ok(Start { command, beside: Some(Box::new(s)) })
    }
}
struct Server { server: Child, sock: PathBuf }
impl Drop for Server { fn drop(&mut self) { drop(self.server.stdin.take()); let _ = self.server.wait(); let _ = std::fs::remove_file(&self.sock); } }

/// Runs the server as our child and ends it when the app is gone, however that happened: the system closes the pipe.
/// Asked politely, Codex first finishes its turn, unseen and with the conversation locked (measured: 19 s), so it gets two seconds.
pub fn guard(command: &[String]) -> i32 {
    let Ok(mut c) = Command::new(&command[0]).args(&command[1..]).stdin(Stdio::null()).spawn() else { return 127 };
    let pid = c.id() as i32;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        unsafe { libc::kill(pid, libc::SIGTERM); std::thread::sleep(Duration::from_secs(2)); libc::kill(pid, libc::SIGKILL); }
    });
    c.wait().ok().and_then(|s| s.code()).unwrap_or(1)
}

/// Starts the app-server and returns the command for the terminal interface.
/// What `em` sets itself cannot come from the person's own options.
fn accepts(args: &[String]) -> anyhow::Result<()> {
    if args.iter().any(|a| a.starts_with("--remote") || a.contains("developer_instructions") || a == "resume" || a == "fork") { bail!("`em` sets --remote, developer_instructions and the session itself; use `em run codex --resume` to continue"); }
    Ok(())
}
fn start(c: &Client, l: &Launch) -> anyhow::Result<(Server, Command)> {
    let (args, notice) = (l.args, l.notice);
    let q = |s: &str| serde_json::to_string(s).unwrap(); let (Some((tools, with)), Some((guard, by))) = (l.back.tools.split_first(), l.back.guard.split_first()) else { bail!("no command for the tools or the guard") }; let with = [with, &["--page".into(), PAGE.into()]].concat();
    let ours: Vec<String> = [format!("mcp_servers.em.command={}", q(tools)), format!("mcp_servers.em.args={}", json!(with)), "mcp_servers.em.default_tools_approval_mode=\"approve\"".into(), format!("developer_instructions={}", q(notice))].into_iter().flat_map(|x| ["-c".into(), x]).collect();
    let run = c.home.join("run"); private_dir(&run)?;
    let sock = run.join(format!("codex-{}.sock", std::process::id())); let _ = std::fs::remove_file(&sock);
    let addr = format!("unix://{}", sock.to_str().context("path")?);
    if addr.len() > 110 { bail!("the path {} is too long for a socket; choose a shorter EM_HOME", sock.display()); }
    let theirs: Vec<String> = args.windows(2).filter(|w| w[0] == "-c" || w[0] == "--config").flat_map(|w| w.to_vec()).collect();
    let log = private_file(&run.join("codex.log"), false)?;
    let mut guarded = Command::new(guard);
    l.prepare_host(&mut guarded);
    em_client::brief::for_host(&mut guarded);
    let server = guarded.args(by).args(["codex", "app-server", "--listen", &addr]).args(&theirs).args(&ours).stdin(Stdio::piped()).stdout(log.try_clone()?).stderr(log).process_group(0).spawn().context("could not start codex")?;
    let mut x = Server { server, sock };
    let t = Instant::now(); while !x.sock.exists() { if t.elapsed() > Duration::from_secs(15) || x.server.try_wait()?.is_some() { let l = std::fs::read_to_string(run.join("codex.log")).unwrap_or_default(); bail!("codex app-server did not start: {}", l.trim().chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect::<String>()); } std::thread::sleep(Duration::from_millis(50)); }
    let mut k = Command::new("codex");
    if let Some(r) = l.reference.filter(|_| l.resume) { k.args(["resume", r]); }
    k.args(["--remote", &addr]).args(&ours).args(args);
    Ok((x, k))
}

struct Link { ws: WebSocket<UnixStream>, n: i64, later: VecDeque<Value> }
impl Link {
    fn new(p: &Path) -> anyhow::Result<Link> {
        let s = UnixStream::connect(p)?;
        let (ws, _) = tungstenite::client("ws://localhost/", s).map_err(|e| anyhow::anyhow!("{e}"))?;
        ws.get_ref().set_read_timeout(Some(Duration::from_millis(100)))?;
        let mut l = Link { ws, n: 0, later: VecDeque::new() };
        l.ask("initialize", json!({"clientInfo": {"name": "elastic-message", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": true}}))?;
        l.ws.send(Message::text(json!({"method": "initialized"}).to_string()))?;
        Ok(l)
    }
    fn read(&mut self) -> anyhow::Result<Option<Value>> {
        match self.ws.read() { Ok(Message::Text(t)) => Ok(serde_json::from_str(&t).ok()), Ok(_) => Ok(None), Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None), Err(e) => Err(e.into()) }
    }
    fn ask(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        self.n += 1; let n = self.n;
        self.ws.send(Message::text(json!({"id": n, "method": method, "params": params}).to_string()))?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            let Some(mut m) = self.read()? else { continue };
            if m["method"].is_string() { self.later.push_back(m); } else if m["id"] == n { if m["error"].is_object() { bail!("{method}: {}", m["error"]["message"]); } return Ok(m["result"].take()); }
        }
        bail!("{method}: no answer")
    }
}

/// Follows the conversation until the connection closes. Requests meant for the person, such as approvals, are never answered here.
fn attend(c: &Client, sock: &Path) -> anyhow::Result<()> {
    let mut l = Link::new(sock)?;
    let thread = loop { if let Some(t) = l.ask("thread/loaded/list", json!({}))?["data"][0].as_str() { break t.to_string(); } std::thread::sleep(Duration::from_millis(200)); };
    let mut turn: Option<String> = None; let mut asks = false; // it waits for the person's approval
    // Codex can be followed only once the first turn is on disk, so this is repeated until it works.
    // A last turn that was there at once is from before this launch; one that we had to wait for is of this one.
    let (mut following, mut tried, mut waited, mut looked) = (false, Instant::now(), false, None::<Instant>);
    c.call("session.ref", json!({"ref": thread}))?;
    let state = |s: &str| c.call("session.state", json!({"state": s})).map(drop);
    let (arm, armed) = mpsc::channel::<()>(); let (tell, told) = mpsc::channel::<Value>();
    let c2 = c.clone();
    std::thread::spawn(move || while armed.recv().is_ok() {
        let r = c2.call_in("delivery.wait", json!({"seconds": 20}), Duration::from_secs(25)).unwrap_or_else(|_| { std::thread::sleep(Duration::from_secs(1)); Value::Null });
        if tell.send(r).is_err() { return; }
    });
    arm.send(())?;
    loop {
        if !following && tried.elapsed() > Duration::from_millis(300) {
            tried = Instant::now();
            let now = l.ask("thread/resume", json!({"threadId": thread, "excludeTurns": true})); following = now.is_ok();
            if let Ok(r) = &now { asks = r["thread"]["status"]["activeFlags"].as_array().is_some_and(|f| !f.is_empty()); }
            if following {
                let r = l.ask("thread/turns/list", json!({"threadId": thread, "limit": 1}))?;
                let last = &r["data"][0]; turn = Some(last).filter(|t| t["status"] == "inProgress").and_then(|t| t["id"].as_str().map(Into::into));
                state(if asks { "blocked" } else if turn.is_some() { "working" } else if waited && last["status"] == "interrupted" { "blocked" } else { "idle" })?;
            } else {
                waited = true; let r = l.ask("thread/read", json!({"threadId": thread}))?; let r = &r["thread"];
                // Nobody has spoken to it yet: it can be reached. Afterwards, how its turn stands is unknown until it can be followed.
                state(if r["status"]["type"] == "idle" && r["preview"].as_str().unwrap_or("").is_empty() { "idle" } else { "working" })?;
            }
        }
        let m = match l.later.pop_front() { Some(m) => Some(m), None => l.read()? };
        if let Some(m) = m.filter(|m| m["params"]["threadId"] == thread.as_str()) {
            match m["method"].as_str().unwrap_or("") {
                "turn/started" => { asks = false; looked = None; turn = m["params"]["turn"]["id"].as_str().map(Into::into); let _ = state("working"); continue; } // it may ask something at once: hear that first
                "turn/completed" => { asks = false; turn = None; let _ = state(if m["params"]["turn"]["status"] == "interrupted" { "blocked" } else { "idle" }); } // the person stopped it: stay quiet until they go on
                "item/completed" if m["params"]["item"]["type"] == "contextCompaction" => c.brief_again(),
                "thread/status/changed" => if turn.is_some() { let waits = m["params"]["status"]["activeFlags"].as_array().is_some_and(|f| !f.is_empty()); asks = waits; let _ = state(if waits { "blocked" } else { "working" }); },
                _ => {}
            }
        }
        // What the person has to say does not come from the broker.
        if !asks && l.later.is_empty() && looked.is_none_or(|l| l.elapsed() > Duration::from_secs(1)) {
            looked = Some(Instant::now()); let point = if turn.is_some() { c.brief_changed().then_some("working") } else { c.brief_wakes(Duration::from_secs(1)).then_some("idle") };
            if point.is_some() && let Err(e) = hand(c, &mut l, &thread, &mut turn, point) { eprintln!("em: {e}\r"); }
        }
        // What was announced before it asked waits, too.
        if !asks && l.later.is_empty() && let Ok(r) = told.try_recv() {
            if let Err(e) = hand(c, &mut l, &thread, &mut turn, r["pending"].as_str()) { eprintln!("em: {e}\r"); std::thread::sleep(Duration::from_millis(500)); }
            arm.send(())?;
        }
    }
}
fn hand(c: &Client, l: &mut Link, thread: &str, turn: &mut Option<String>, point: Option<&str>) -> anyhow::Result<()> {
    let Some(point) = point.filter(|p| (*p == "idle") == turn.is_none()) else { return Ok(()) };
    let Some(taken) = c.take(point, Duration::from_secs(5))? else { return Ok(()) };
    let input = json!([{"type": "text", "text": taken.text()}]);
    // Both fail if the conversation has moved on; the broker then offers the message again.
    let done = match turn { Some(id) => l.ask("turn/steer", json!({"threadId": thread, "expectedTurnId": id, "input": input})), None => l.ask("turn/start", json!({"threadId": thread, "input": input})) };
    match done {
        Ok(a) => { if turn.is_none() { *turn = a["turn"]["id"].as_str().map(Into::into); } c.given(&taken.receipt(), Duration::from_secs(1)); c.confirm(&taken.receipt(), Duration::from_secs(5)) }
        Err(e) => { if turn.is_none() { c.call("session.state", json!({"state": "idle"}))?; } Err(e) }
    }
}
