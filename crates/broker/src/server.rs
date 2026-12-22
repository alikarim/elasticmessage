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
        if let Some(c) = self.time.due() { match self.b.keep(&c) { Ok(()) => self.time.kept = Some(c), Err(e) => eprintln!("the time could not be kept: {e}") } }
        t
    }
}
/// The broker's time. It follows the time of day forward and never goes back: when the computer's clock is set back, it goes
/// on by the time that has passed, asleep or not. Otherwise every lease, limit and life would last longer by that much.
struct Time { last: Duration, seen: Duration, boot: String, kept: Option<Checkpoint> }
impl Time {
    /// In the same start of the computer, a checkpoint and the time that has passed since give the broker's time exactly,
    /// whatever was done to the clock meanwhile. After another start nobody knows how long the computer was off. Then the
    /// time of day counts, but nothing before the checkpoint or the latest moment in the store. If the clock was behind,
    /// or was set back meanwhile, time off can be missed; time that did not pass is not counted.
    fn new(latest: i64, kept: Option<Checkpoint>, boot: String, elapsed: Duration) -> Time {
        let ms = |x: i64| Duration::from_millis(x.max(0) as u64);
        let known = kept.as_ref().map_or(Duration::ZERO, |c| ms(c.broker) + if !boot.is_empty() && c.boot == boot { elapsed.saturating_sub(ms(c.elapsed)) } else { Duration::ZERO });
        Time { last: known.max(Duration::from_secs(latest.max(0) as u64)), seen: elapsed, boot, kept: None }
    }
    fn step(&mut self, wall: Duration, elapsed: Duration) -> i64 { self.last = wall.max(self.last + elapsed.saturating_sub(self.seen)); self.seen = elapsed; self.last.as_secs() as i64 }
    /// A new checkpoint, at the start, when the time of day has pulled the broker's time forward, and once a minute, so that
    /// a restart of the computer cannot take more than that away.
    fn due(&self) -> Option<Checkpoint> {
        let c = Checkpoint { broker: self.last.as_millis() as i64, elapsed: self.seen.as_millis() as i64, boot: self.boot.clone() };
        let same = self.kept.as_ref().is_some_and(|k| ((c.broker - c.elapsed) - (k.broker - k.elapsed)).abs() < 100 && c.elapsed - k.elapsed < 60_000); (!same).then_some(c)
    }
}
/// With no agent running and nobody connected for this long, the broker leaves. The next client starts it again.
const LINGER: Duration = Duration::from_secs(60);

pub fn serve(home: &Path) -> anyhow::Result<()> {
    unsafe { libc::umask(0o077); }
    std::fs::create_dir_all(home)?; std::fs::set_permissions(home, PermissionsExt::from_mode(0o700))?;
    let lock = std::fs::File::create(home.join("broker.lock"))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 { return Ok(()); } // another broker is already here
    let sock = home.join("broker.sock"); let _ = std::fs::remove_file(&sock);
    let b = Broker::open(&home.join("em.db"))?; let time = Time::new(b.latest()?, b.checkpoint()?, em_clock::boot(), em_clock::elapsed());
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
    /// The computer's clock is set back and forward, the computer sleeps, the broker stops and starts, the computer restarts,
    /// in any order. As long as the computer does not restart, the broker's time is what has really passed, to the
    /// millisecond, and more only by as much as the clock was ever ahead of the truth. A restart of the computer can take
    /// away the time off and a minute before it, never more.
    #[test] fn time_is_kept_through_any_order_of_events() {
        for seed in 1..=20_000u64 {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15); let mut pick = |n: i64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n as u64) as i64 };
            let d = |n: i64| Duration::from_millis(n as u64); const T: i64 = 1_000_000_000; let start = |kept: &Option<Checkpoint>, latest: i64, boot: i64, up: i64| Time::new(latest / 1000, kept.clone(), boot.to_string(), d(up));
            // What is true, and what the computer shows. `lost`: what restarts of the computer may take. `over`: how far the clock was ever ahead.
            let (mut truth, mut wall, mut up, mut boot, mut kept, mut lost, mut over, mut latest) = (T, T, 500_000, 0, None, 0, 0, 0); let mut t = start(&kept, 0, boot, up); let mut log = vec![];
            for turn in 0..14 {
                let (what, n) = if turn == 0 { (9, 0) } else { let (w, most) = (pick(8), [900, 9_000, 4_000_000][pick(3) as usize]); (w, 1 + pick(most)) }; log.push((what, n)); let off = |clock: i64| clock * (1 + n % 3) / 3;
                match what {
                    0 => wall -= n,
                    1 => wall += n,
                    2 => wall += (truth - wall) / (1 + n % 3), // corrected, in part or whole
                    3 | 4 => { wall += n; truth += n; up += n; } // asleep or awake
                    5 | 6 => { // the broker is off, and the clock may be corrected or set back meanwhile
                        wall += n; truth += n; up += n; match n % 4 { 0 => wall += off(truth - wall), 1 => wall -= off(3_600_000), _ => {} } t = start(&kept, latest, boot, up);
                    }
                    7 => { wall += n; truth += n; up = pick(9000); boot += 1; lost += n + 60_000; match n % 4 { 0 => wall += off(truth - wall), 1 => wall -= off(3_600_000), _ => {} } t = start(&kept, latest, boot, up); }
                    _ => {}
                }
                over = over.max(wall - truth); t.step(d(wall), d(up)); if let Some(c) = t.due() { t.kept = Some(c.clone()); kept = Some(c); } if n % 5 == 0 { latest = t.last.as_millis() as i64; }
                let now = t.last.as_millis() as i64; let slack = 100 * i64::from(over > 0); // what a checkpoint may leave out when the clock pulls
                assert!(now >= truth - lost - slack, "seed {seed}: {} ms too few. {log:?}", truth - lost - now); assert!(now <= truth + over, "seed {seed}: {} ms too many. {log:?}", now - truth - over);
            }
        }
    }
}
