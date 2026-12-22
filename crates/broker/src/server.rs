//! The broker process: a Unix socket, one JSON object per line, one thread per connection.
use crate::{broker::*, peer};
use em_protocol::{Refusal, VERSION, number, refuse};
use serde_json::{Value, json};
use std::{collections::HashMap, io::{BufRead, BufReader, Write}, os::{fd::AsRawFd, unix::{fs::{MetadataExt, PermissionsExt}, net::{UnixListener, UnixStream}}}, path::Path, sync::{Arc, Condvar, Mutex}, time::Duration};

struct State { b: Broker, time: Time, waiters: HashMap<String, u64>, connections: usize }
type Shared = Arc<(Mutex<State>, Condvar)>;
impl State {
    fn now(&mut self) -> i64 {
        let t = self.time.step(em_clock::wall(), em_clock::elapsed());
        if let Some(a) = self.time.changed() { if let Err(e) = self.b.set_ahead(a) { eprintln!("the clock was set, and this could not be kept: {e}"); } }
        t
    }
}
/// The broker's time. It follows the time of day forward and never goes back: when the computer's clock is set back, it goes
/// on by the time that has passed, asleep or not, and is ahead of the clock from then on. Otherwise every lease, limit and
/// life would last longer by that much. How far it is ahead is kept, for the next start.
struct Time { last: Duration, seen: Duration, wall: Duration, kept: i64 }
impl Time {
    /// `latest`: the latest moment in the store. The clock may have been set back while no broker ran; then nobody knows
    /// how much time has passed since. `ahead`: what the last broker kept.
    fn new(latest: i64, ahead: i64, wall: Duration, elapsed: Duration) -> Time {
        let s = |x: i64| Duration::from_secs(x.max(0) as u64); Time { last: s(latest).max(wall + s(ahead)), seen: elapsed, wall, kept: ahead }
    }
    fn step(&mut self, wall: Duration, elapsed: Duration) -> i64 { self.last = wall.max(self.last + elapsed.saturating_sub(self.seen)); self.seen = elapsed; self.wall = wall; self.last.as_secs() as i64 }
    /// How far it is ahead, if that has changed by more than two clocks differ in a day.
    fn changed(&mut self) -> Option<i64> { let a = (self.last - self.wall).as_secs() as i64; if (a - self.kept).abs() < 2 { return None; } self.kept = a; Some(a) }
}
/// With no agent running and nobody connected for this long, the broker leaves. The next client starts it again.
const LINGER: Duration = Duration::from_secs(60);

pub fn serve(home: &Path) -> anyhow::Result<()> {
    unsafe { libc::umask(0o077); }
    std::fs::create_dir_all(home)?; std::fs::set_permissions(home, PermissionsExt::from_mode(0o700))?;
    let lock = std::fs::File::create(home.join("broker.lock"))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 { return Ok(()); } // another broker is already here
    let sock = home.join("broker.sock"); let _ = std::fs::remove_file(&sock);
    let b = Broker::open(&home.join("em.db"))?; let time = Time::new(b.latest()?, b.ahead()?, em_clock::wall(), em_clock::elapsed());
    let s: Shared = Arc::new((Mutex::new(State { b, time, waiters: HashMap::new(), connections: 0 }), Condvar::new()));
    { let mut g = s.0.lock().unwrap(); let now = g.now(); g.b.tick(now, peer::alive)?; }
    let l = UnixListener::bind(&sock)?;
    std::fs::write(home.join("broker.pid"), std::process::id().to_string())?;
    let file = |p: &Path| std::fs::metadata(p).map(|m| (m.dev(), m.ino())).ok(); let mine = file(&sock);
    let t = s.clone();
    std::thread::spawn(move || { let mut quiet = em_clock::elapsed(); loop {
        em_clock::sleep(Duration::from_secs(1));
        let mut g = t.0.lock().unwrap(); let now = g.now();
        // Somebody deleted or replaced the socket. Nobody can reach this broker, and its lock would keep out the next one.
        if file(&sock) != mine { eprintln!("the socket is gone; leaving"); std::process::exit(0); }
        if let Err(e) = g.b.tick(now, peer::alive) { eprintln!("tick: {e}"); }
        if g.connections > 0 || g.b.live_sessions().unwrap_or(1) > 0 { quiet = em_clock::elapsed(); }
        if em_clock::elapsed() - quiet > LINGER { let _ = std::fs::remove_file(&sock); std::process::exit(0); }
        drop(g); t.1.notify_all();
    } });
    for c in l.incoming() { let (c, s) = (c?, s.clone()); std::thread::spawn(move || { s.0.lock().unwrap().connections += 1; let _ = connection(c, &s); s.0.lock().unwrap().connections -= 1; }); }
    Ok(())
}
fn connection(mut c: UnixStream, s: &Shared) -> std::io::Result<()> {
    let Some(peer) = peer::of(&c) else { return Ok(()) };
    let mut r = BufReader::new(c.try_clone()?); let mut line = String::new();
    while { line.clear(); r.read_line(&mut line)? > 0 } {
        let q: Value = serde_json::from_str(&line).unwrap_or_default();
        let a = match em_protocol::read(&line).and_then(|_| call(s, &peer, &c, q["v"].as_str().unwrap_or(""), q["method"].as_str().unwrap_or(""), q["params"].clone())) { Ok(v) => json!({"id": q["id"], "result": v}), Err(e) => json!({"id": q["id"], "error": {"code": number(e.code), "message": e.why, "data": {"name": e.code}}}) };
        c.write_all((a.to_string() + "\n").as_bytes())?;
    }
    Ok(())
}
fn read<T: serde::de::DeserializeOwned>(p: Value) -> Result<T, Refusal> { serde_json::from_value(p).map_err(|e| Refusal { code: "invalid", why: e.to_string() }) }
fn hung_up(c: &UnixStream) -> bool { let mut b = 0u8; unsafe { libc::recv(c.as_raw_fd(), (&raw mut b).cast(), 1, libc::MSG_PEEK | libc::MSG_DONTWAIT) == 0 } }

fn call(s: &Shared, peer: &peer::Peer, c: &UnixStream, v: &str, method: &str, p: Value) -> Result<Value, Refusal> {
    // While the major is 0 a minor version may change what something means.
    if v != VERSION { return refuse("invalid", format!("this broker speaks {VERSION}, not {v:?}. Use the same version on both sides")); }
    let mut g = s.0.lock().unwrap(); let now = g.now();
    let who = g.b.caller(&peer.chain)?;
    // The person is at a terminal. A program without one, such as a detached helper, does not act for them.
    let person = || if peer.tty { Ok(()) } else { refuse("denied", "only the person can do this, in their own terminal") };
    let sid = || if let Caller::Agent { session, .. } = &who { Ok(session.clone()) } else { refuse("denied", "this is for programs that a client app started") };
    let id = || p["id"].as_str().unwrap_or("").to_string();
    let r = match method {
        "session.open" => { person()?; let first = peer.chain[0]; g.b.open_session(&who, &read(p)?, first, now)? }
        "session.last" => json!(g.b.last_ref(p["name"].as_str().unwrap_or(""), p["host"].as_str().unwrap_or(""))?),
        "session.ref" => { g.b.set_ref(&sid()?, p["ref"].as_str().filter(|r| !r.is_empty()).ok_or(Refusal { code: "invalid", why: "`ref` is missing".into() })?, now)?; Value::Null }
        "session.state" => { g.b.set_state(&sid()?, p["state"].as_str().unwrap_or(""))?; Value::Null }
        "session.end" => { g.b.end_session(&sid()?, now)?; Value::Null }
        "message.send" => { let m = g.b.send(&who, read(p)?, now)?; json!({"id": m.id, "repeat": m.repeat, "note": m.note}) }
        "delivery.take" => {
            let sid = sid()?;
            let point = read(p["point"].clone())?;
            g.b.take(&sid, point, now)?.map(|t| json!({"text": t.text, "receipt": t.receipt})).unwrap_or_default()
        }
        "delivery.confirm" => { g.b.confirm(&sid()?, &read::<Vec<(i64, i64)>>(p["receipt"].clone())?, now)?; Value::Null }
        "delivery.wait" => {
            let sid = sid()?; let until = em_clock::elapsed() + Duration::from_secs(p["seconds"].as_u64().unwrap_or(30));
            let only_idle = p["only_idle"].as_bool().unwrap_or(false);
            let mine = { let n = g.waiters.entry(sid.clone()).or_default(); *n += 1; *n };
            loop {
                if g.waiters[&sid] != mine { return Ok(json!({"pending": null, "replaced": true})); }
                let now = g.now();
                if let Some(x) = g.b.pending(&sid, only_idle, now)? { return Ok(json!({"pending": match x { Point::Idle => "idle", _ => "working" }})); }
                if em_clock::elapsed() >= until || hung_up(c) { return Ok(json!({"pending": null})); }
                g = s.1.wait_timeout(g, Duration::from_secs(1)).unwrap().0;
            }
        }
        "agents.list" => g.b.agents(&who)?,
        "requests.list" => g.b.requests(&who, p["all"].as_bool().unwrap_or(false))?,
        "messages.list" => g.b.messages(&who, &read(if p.is_null() { json!({}) } else { p })?)?,
        "request.retry" => { person()?; g.b.retry(&who, &id(), now)?; Value::Null }
        "request.close" => { person()?; g.b.close(&who, &id(), now)?; Value::Null }
        m => return refuse("unknown_method", format!("no method `{m}`")),
    };
    drop(g); s.1.notify_all();
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The computer's clock is set back or forward, the computer sleeps, the broker stops and starts, in any order. The
    /// broker's time is never behind what has really passed, and ahead of it only as far as the clock was set forward. The
    /// one thing that it cannot know is a clock set back while no broker ran: that costs what passed since the last moment
    /// in the store, once, and not again with each start.
    #[test] fn time_is_kept_through_any_order_of_events() {
        for seed in 1..=20_000u64 {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15); let mut pick = |n: i64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n as u64) as i64 };
            let s = |n: i64| Duration::from_secs(n as u64); const T: i64 = 1_000_000;
            // `real` is what truly passes. The store knows `latest` and `kept`; `lost` is what nobody can know, `early` how far the clock was set forward.
            let (mut real, mut wall, mut boot) = (0, T, 500); let mut t = Time::new(0, 0, s(wall), s(boot)); let (mut latest, mut kept, mut lost, mut early) = (T, 0, 0, 0); let mut before = T; let mut log = vec![];
            for _ in 0..12 {
                let (what, n) = (pick(6), 1 + pick(5000)); log.push((what, n));
                match what {
                    0 => wall -= n,
                    1 => { wall += n; early += n; }
                    2 | 3 => { wall += n; real += n; boot += n; } // asleep or awake: the clock counts both
                    4 => latest = before, // a message is stored
                    _ => { // off for a while; the computer may restart, and its clock may be set back meanwhile
                        let back = if pick(2) == 0 { pick(5000) } else { 0 }; wall += n - back; real += n; boot = if pick(2) == 0 { 0 } else { boot + n };
                        if back > 0 { lost += (before - latest) + n; before = latest; } t = Time::new(latest, kept, s(wall), s(boot));
                    }
                }
                let now = t.step(s(wall), s(boot)); if let Some(a) = t.changed() { kept = a; }
                assert!(now >= before, "seed {seed}: it went back. {log:?}"); assert!(now - T >= real - lost - 12, "seed {seed}: {} s passed, {} counted, {lost} cannot be known. {log:?}", real, now - T); assert!(now - T <= real + early + 12, "seed {seed}: {real} s passed, {} counted. {log:?}", now - T);
                before = now;
            }
        }
    }
}
