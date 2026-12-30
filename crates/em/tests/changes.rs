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
    w.start("b", &[]);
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
}
