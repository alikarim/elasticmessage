//! The way through the socket, as hooks and tools go it: a new connection for each call, the caller found by its process.
//! It must run in a terminal, because only a person may open a session: script -q /dev/null target/release/examples/socket EM_BINARY
use em_client::Client;
use serde_json::{Value, json};
use std::{process::Command, time::Instant};
fn ms(mut v: Vec<f64>) -> String { v.sort_by(f64::total_cmp); format!("{:.2} / {:.2} / {:.2}", v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1]) }
fn time(n: usize, mut f: impl FnMut(usize)) -> String { ms((0..n).map(|i| { let t = Instant::now(); f(i); t.elapsed().as_secs_f64() * 1000.0 }).collect()) }
fn open(c: &Client, name: &str) { c.call("session.open", json!({"name": name, "host": "t", "project": "/p", "host_ref": null, "tasks_from": []})).unwrap(); c.call("session.state", json!({"state": "idle"})).unwrap(); }
/// Waits, takes, confirms; returns the text.
fn receive(c: &Client) -> String { loop { if c.wait(false).is_none() { std::process::exit(0); } let t = c.call("delivery.take", json!({"point": "idle"})).unwrap(); if let Some(x) = t["items"][0]["text"].as_str() { c.call("delivery.confirm", json!({"receipt": [t["items"][0]["receipt"]]})).unwrap(); return x.into(); } } }
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).is_some_and(|x| x == "echo") { // the second agent answers at once
        let c = Client { home: a[2].clone().into(), broker: vec![] }; open(&c, "b"); std::fs::write(c.home.join("ready"), "").unwrap();
        loop { let t = receive(&c); let id = t.split("id=\"").nth(1).unwrap().split('"').next().unwrap(); c.call("message.send", json!({"kind": "reply", "reply_to": id, "parts": [{"type": "text", "text": "yes"}]})).unwrap(); c.call("session.state", json!({"state": "idle"})).unwrap(); }
    }
    let home = std::path::PathBuf::from(format!("/tmp/emsock{}", std::process::id())); std::fs::create_dir_all(&home).unwrap(); let c = Client { home: home.clone(), broker: vec![] };
    let mut broker = Command::new(&a[1]).arg("--home").arg(&home).arg("broker").spawn().unwrap(); while c.call("participants.list", json!({})).is_err() { std::thread::sleep(std::time::Duration::from_millis(20)); }
    let mut echo = Command::new(std::env::current_exe().unwrap()).arg("echo").arg(&home).spawn().unwrap(); while !home.join("ready").exists() { std::thread::sleep(std::time::Duration::from_millis(20)); } open(&c, "a");
    println!("median / p95 / longest, in ms");
    println!("a call that finds nothing (each tool use of an agent)   {}", time(1000, |_| { c.call("delivery.take", json!({"point": "working"})).unwrap(); }));
    let mut texts = 0; c.call("session.state", json!({"state": "idle"})).unwrap();
    // 19 a minute are allowed, so few are measured.
    println!("question, wake, answer, wake: the whole way there and back  {}", time(19, |i| { c.call("message.send", json!({"kind": "ask", "to": ["b"], "parts": [{"type": "text", "text": format!("q{i}")}]})).unwrap(); assert!(receive(&c).contains("yes")); texts += 1; c.call("session.state", json!({"state": "idle"})).unwrap(); }));
    for n in [4, 16, 64] { let t = Instant::now(); let v: Vec<f64> = std::thread::scope(|s| { let h: Vec<_> = (0..n).map(|_| s.spawn(|| (0..50).map(|_| { let t = Instant::now(); let _: Value = c.call("participants.list", json!({})).unwrap(); t.elapsed().as_secs_f64() * 1000.0 }).collect::<Vec<_>>())).collect(); h.into_iter().flat_map(|h| h.join().unwrap()).collect() }); println!("{n:>2} callers at once: {:>6.0} calls a second, {}", v.len() as f64 / t.elapsed().as_secs_f64(), ms(v)); }
    echo.kill().unwrap(); let _ = echo.wait(); broker.kill().unwrap(); let _ = broker.wait(); std::fs::remove_dir_all(&home).unwrap(); assert_eq!(texts, 19);
}
