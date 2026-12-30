//! Exercise the real Unix socket without a provider account.
mod world;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    time::Duration,
};
use world::*;

fn start(w: &World, method: &str, p: Value) -> UnixStream {
    let mut s = UnixStream::connect(w.file("h/broker.sock")).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    writeln!(
        s,
        "{}",
        json!({"v":"em/0.3","method":method,"id":1,"params":p})
    )
    .unwrap();
    s
}
fn read(s: UnixStream) -> Value {
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}
fn rpc(w: &World, m: &str, p: Value) -> Value {
    let a = read(start(w, m, p));
    assert!(a.get("error").is_none(), "{a}");
    a["result"].clone()
}
fn cursor(w: &World) -> Value {
    rpc(w, "changes.wait", json!({}))
}
fn after(c: &Value, sec: u64) -> Value {
    json!({"epoch":c["epoch"],"after_rev":c["rev"],"seconds":sec})
}
fn agent(w: &World, n: &str, m: &str, p: Value) -> Value {
    let q = json!({"v":"em/0.3","id":1,"method":m,"params":p});
    let out = w.run(n, &format!("echo '{q}' | {NC} {}/broker.sock", w.home()));
    serde_json::from_str(&out).unwrap()
}
#[test]
fn no_lost_window_or_read_feedback() {
    let mut w = World::new();
    w.start("a", &[]);
    let c = cursor(&w);
    assert!(c["epoch"].is_string() && c["rev"].is_number());
    assert_eq!(
        agent(&w, "a", "changes.wait", json!({}))["error"]["data"]["name"],
        "denied"
    );
    let _ = w.status();
    assert_eq!(rpc(&w, "changes.wait", after(&c, 1))["changed"], false);
    w.hook("a", "permission");
    assert_eq!(rpc(&w, "changes.wait", after(&c, 0))["changed"], true);
    let c = cursor(&w);
    let wait = start(&w, "changes.wait", after(&c, 6));
    unsafe {
        libc::kill(w.launcher("a"), libc::SIGKILL);
    }
    assert_eq!(read(wait)["result"]["changed"], true);
    assert_eq!(w.agent("a"), "gone");
}
#[test]
fn cap_and_cancel() {
    let mut w = World::new();
    w.start("a", &[]);
    let c = cursor(&w);
    let mut sockets: Vec<_> = (0..9)
        .map(|_| start(&w, "changes.wait", after(&c, 9)))
        .collect();
    let pos = || {
        sockets.iter().position(|s| {
            let mut p = libc::pollfd {
                fd: std::os::fd::AsRawFd::as_raw_fd(s),
                events: libc::POLLIN,
                revents: 0,
            };
            unsafe { libc::poll(&mut p, 1, 0) > 0 }
        })
    };
    assert!(until(4, || pos().is_some()));
    let i = pos().unwrap();
    assert_eq!(
        read(sockets.swap_remove(i))["error"]["data"]["name"],
        "rate_limited"
    );
    assert_eq!(sockets.len(), 8);
    assert_eq!(cursor(&w)["rev"], c["rev"]);
    drop(sockets.pop());
    std::thread::sleep(Duration::from_millis(1300));
    assert_eq!(rpc(&w, "changes.wait", after(&c, 1))["changed"], false);
    w.hook("a", "permission");
    for s in sockets {
        assert_eq!(read(s)["result"]["changed"], true);
    }
}
#[test]
fn deadline_and_restart() {
    let mut w = World::new();
    w.start("a", &[]);
    let route = json!({"via":"local","target":"test"});
    w.start("b", &["--reach", &route.to_string()]);
    let a = agent(
        &w,
        "a",
        "message.send",
        json!({"kind":"ask","to":["b"],"parts":[{"type":"text","text":"deadline"}],"expires_in_s":3}),
    );
    assert!(a["result"]["id"].is_string(), "{a}");
    let c = cursor(&w);
    assert_eq!(rpc(&w, "changes.wait", after(&c, 7))["changed"], true);
    assert_eq!(w.status()["requests"][0]["state"], "expired");
    let old = w.broker();
    unsafe {
        libc::kill(old, libc::SIGKILL);
    }
    assert!(until(10, || unsafe { libc::kill(old, 0) } != 0));
    assert!(until(12, || w.status()["agents"].is_array() && w.broker() != old));
    let mut same = cursor(&w);
    same["epoch"] = c["epoch"].clone();
    let next = rpc(&w, "changes.wait", after(&same, 0));
    assert_ne!(next["epoch"], c["epoch"]);
    assert_eq!(next["changed"], true);
    let rows = rpc(&w, "participants.list", json!({"include_reach":true}));
    assert_eq!(rows[1]["reach"], route);
}

#[test]
fn reach_is_private_and_scoped_to_the_last_launch() {
    let mut w = World::new();
    let route = json!({"via":"sona","target":"agent-42","resume":true});
    w.start("a", &[]);
    w.start("b", &["--tasks-from", "a", "--reach", &route.to_string()]);
    let list = || rpc(&w, "participants.list", json!({"include_reach":true}));
    assert_eq!(cursor(&w)["reach"], true);
    assert_eq!(list()[1]["reach"], route);
    assert!(
        rpc(&w, "participants.list", json!({}))[1]
            .get("reach")
            .is_none()
    );
    let peer = agent(&w, "a", "participants.list", json!({"include_reach":true}));
    assert_eq!(peer["result"][1]["name"], "b");
    assert!(peer["result"][1].get("reach").is_none());
    let denied = agent(
        &w,
        "a",
        "session.open",
        json!({"name":"c","host":"claude","project":"x","reach":route}),
    );
    assert_eq!(denied["error"]["data"]["name"], "denied");
    w.tool("a", "task", json!({"to":"b","text":"build"}));
    w.hook("b", "stop");
    let c = cursor(&w);
    unsafe {
        libc::kill(w.launcher("b"), libc::SIGKILL);
    }
    assert_eq!(rpc(&w, "changes.wait", after(&c, 6))["changed"], true);
    assert_eq!(list()[1]["state"], "gone");
    assert_eq!(list()[1]["reach"], route);
    assert_eq!(list()[1]["delivery_waiting"], true);
    assert_eq!(w.status()["requests"][0]["state"], "uncertain");
    let c = cursor(&w);
    let sent = agent(
        &w,
        "a",
        "message.send",
        json!({"kind":"ask","to":["b"],"parts":[{"type":"text","text":"offline"}]}),
    );
    assert!(sent["result"]["id"].is_string(), "{sent}");
    assert_eq!(rpc(&w, "changes.wait", after(&c, 0))["changed"], true);
    let refused = agent(
        &w,
        "a",
        "message.send",
        json!({"kind":"task","to":["b"],"parts":[{"type":"text","text":"no permission"}]}),
    );
    assert_eq!(refused["error"]["data"]["name"], "denied");
    w.start("b", &["--tasks-from", "a", "--resume"]);
    assert!(
        rpc(&w, "participants.list", json!({"include_reach":true}))[1]
            .get("reach")
            .is_none()
    );
}

#[test]
fn observer_example_reads_metadata_without_claiming_or_exposing_content() {
    let mut w = World::new();
    w.start("a", &[]);
    w.start(
        "b",
        &["--reach", r#"{"via":"local","target":"private-route"}"#],
    );
    w.tool("a", "ask", json!({"to":"b","text":"private-question"}));
    let before = cursor(&w);
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills/elastic-message/scripts/observer.py");
    let result = std::process::Command::new("python3")
        .arg(script)
        .arg("--once")
        .env("EM_HOME", w.home())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["participants"].as_array().unwrap().len(), 2);
    assert_eq!(report["requests"][0]["to"], "b");
    assert!(!report.to_string().contains("private-"));
    assert_eq!(rpc(&w, "changes.wait", after(&before, 0))["changed"], false);
}
