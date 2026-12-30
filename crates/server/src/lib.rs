//! The broker process: a Unix socket, one JSON object per line, one thread per connection.
use em_broker::*;
use em_clock::{Since, since};
use em_peer as peer;
use em_protocol::{Refusal, VERSION, number, refuse};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufReader, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

mod changes;
mod clients;
mod limits;
struct State {
    clients: clients::Clients,
    epoch: String,
    observers: limits::Slots,
    b: Broker,
    time: Time,
    waiters: HashMap<String, u64>,
    connections: limits::Slots,
}
type Shared = Arc<(Mutex<State>, Condvar)>;
impl State {
    fn now(&mut self) -> i64 {
        let t = self.time.step(em_clock::wall(), em_clock::elapsed());
        self.b.show(self.time.wall.as_secs() as i64 - t);
        if let Some(c) = self.time.due() {
            match self.b.keep(&c) {
                Ok(()) => self.time.kept = Some(c),
                Err(e) => eprintln!("the time could not be kept: {e}"),
            }
        }
        t
    }
}
fn ms(d: Duration) -> i64 {
    d.as_millis() as i64
}
fn of(x: i64) -> Duration {
    Duration::from_millis(x.max(0) as u64)
}
/// The broker's time. It begins as the time of day and then only counts what passes, asleep or not, whatever is done to the
/// computer's clock. Leases, limits and lives depend on it; what people read shows the time of day.
struct Time {
    last: Duration,
    seen: Duration,
    wall: Duration,
    boot: String,
    kept: Option<Checkpoint>,
}
impl Time {
    /// In the same start of the computer, a checkpoint and what has passed since give the broker's time exactly. After
    /// another start, or if the system does not say whether there was one, only what is certain counts: how long the
    /// computer was off, nobody knows (T4). The second value says so.
    fn new(
        latest: i64,
        kept: Option<Checkpoint>,
        boot: String,
        wall: Duration,
        elapsed: Duration,
    ) -> (Time, bool) {
        let (known, sure) = match &kept {
            None => (wall, true),
            Some(c) => {
                let (d, sure) = match since(&c.boot, of(c.elapsed), &boot, elapsed) {
                    Since::Same(d) => (d, true),
                    Since::Unknown(d) | Since::Restarted(d) => (d, false),
                };
                (of(c.broker) + d, sure)
            }
        };
        (
            Time {
                last: known.max(Duration::from_secs(latest.max(0) as u64)),
                seen: elapsed,
                wall,
                boot,
                kept: None,
            },
            sure,
        )
    }
    fn step(&mut self, wall: Duration, elapsed: Duration) -> i64 {
        self.last += elapsed.saturating_sub(self.seen);
        self.seen = elapsed;
        self.wall = wall;
        self.last.as_secs() as i64
    }
    /// A new checkpoint: at the start, when somebody has set the clock, and once a minute. After a restart of the computer
    /// it says what the clock showed before.
    fn due(&self) -> Option<Checkpoint> {
        let c = Checkpoint {
            broker: ms(self.last),
            wall: ms(self.wall),
            elapsed: ms(self.seen),
            boot: self.boot.clone(),
        };
        let same = self.kept.as_ref().is_some_and(|k| {
            ((c.wall - c.broker) - (k.wall - k.broker)).abs() < 1000
                && c.elapsed - k.elapsed < 60_000
        });
        (!same).then_some(c)
    }
}
/// With no agent running and nobody connected for this long, the broker leaves. The next client starts it again.
const LINGER: Duration = Duration::from_secs(60);

pub fn serve(home: &Path) -> anyhow::Result<()> {
    unsafe {
        libc::umask(0o077);
    }
    std::fs::create_dir_all(home)?;
    std::fs::set_permissions(home, PermissionsExt::from_mode(0o700))?;
    let lock = std::fs::File::create(home.join("broker.lock"))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(());
    } // another broker is already here
    let sock = home.join("broker.sock");
    let _ = std::fs::remove_file(&sock);
    let b = Broker::open(&home.join("em.db"))?;
    let (time, sure) = Time::new(
        b.latest()?,
        b.checkpoint()?,
        em_clock::boot(),
        em_clock::wall(),
        em_clock::elapsed(),
    );
    let slots = limits::Slots::default();
    let s: Shared = Arc::new((
        Mutex::new(State {
            clients: clients::Clients::default(),
            epoch: new_id("epoch_"),
            observers: limits::Slots::default(),
            b,
            time,
            waiters: HashMap::new(),
            connections: slots.clone(),
        }),
        Condvar::new(),
    ));
    // The doubt is stored before the new checkpoint: a broker that stops in between finds the same restart again.
    {
        let mut g = s.0.lock().unwrap_or_else(limits::poisoned);
        if !sure {
            let now = g.time.last.as_secs() as i64;
            g.b.restarted(now, peer::alive)?;
        }
        let now = g.now();
        g.b.tick(now, peer::alive)?;
    }
    let l = UnixListener::bind(&sock)?;
    std::fs::write(home.join("broker.pid"), std::process::id().to_string())?;
    let file = |p: &Path| std::fs::metadata(p).map(|m| (m.dev(), m.ino())).ok();
    let mine = file(&sock);
    let t = s.clone();
    std::thread::spawn(move || {
        let mut quiet = em_clock::elapsed();
        loop {
            em_clock::sleep(Duration::from_secs(1));
            let mut g = t.0.lock().unwrap_or_else(limits::poisoned);
            let now = g.now();
            // Somebody deleted or replaced the socket. Nobody can reach this broker, and its lock would keep out the next one.
            if file(&sock) != mine {
                eprintln!("the socket is gone; leaving");
                std::process::exit(0);
            }
            if let Err(e) = g.b.tick(now, peer::alive) {
                eprintln!("tick: {e}");
            }
            if g.clients.prune(em_clock::elapsed())
                || g.connections.active()
                || g.b.live_sessions().unwrap_or(1) > 0
            {
                quiet = em_clock::elapsed();
            }
            if em_clock::elapsed() - quiet > LINGER {
                let _ = std::fs::remove_file(&sock);
                std::process::exit(0);
            }
            drop(g);
            t.1.notify_all();
        }
    });
    for c in l.incoming() {
        let c = match c {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.raw_os_error(), Some(libc::EMFILE | libc::ENFILE)) => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let Some(permit) = slots.acquire() else {
            continue;
        };
        let shared = s.clone();
        if let Err(e) = std::thread::Builder::new().spawn(move || {
            let _permit = permit;
            let _ = connection(c, &shared);
        }) {
            eprintln!("cannot start broker worker: {e}");
        }
    }
    Ok(())
}
fn connection(c: UnixStream, s: &Shared) -> std::io::Result<()> {
    let Some(peer) = peer::of(&c) else {
        return Ok(());
    };
    c.set_write_timeout(Some(limits::IO_TIME))?;
    let mut link = clients::Link::default();
    let socket = Arc::new(c);
    let mut c = &*socket;
    let mut r = BufReader::new(c.try_clone()?);
    let mut bytes = Vec::new();
    while limits::frame(&mut r, &mut bytes, limits::IO_TIME)? {
        let line = std::str::from_utf8(&bytes).map_err(|_| std::io::ErrorKind::InvalidData)?;
        let q: Value = serde_json::from_str(line).unwrap_or_default();
        let a = match em_protocol::read(line).and_then(|_| {
            call(
                s,
                &peer,
                &socket,
                &mut link,
                q["v"].as_str().unwrap_or(""),
                q["method"].as_str().unwrap_or(""),
                q["params"].clone(),
            )
        }) {
            Ok(v) => json!({"id": q["id"], "result": v}),
            Err(e) => {
                json!({"id": q["id"], "error": {"code": number(e.code), "message": e.why, "data": {"name": e.code}}})
            }
        };
        c.write_all((a.to_string() + "\n").as_bytes())?;
    }
    Ok(())
}
fn read<T: serde::de::DeserializeOwned>(p: Value) -> Result<T, Refusal> {
    serde_json::from_value(p).map_err(|e| Refusal {
        code: "invalid",
        why: e.to_string(),
    })
}
fn hung_up(c: &UnixStream) -> bool {
    let mut byte = 0u8;
    // Probe without consuming a pipelined request or waiting under the broker lock.
    let n = unsafe {
        libc::recv(
            c.as_raw_fd(),
            (&raw mut byte).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    n == 0
        || (n < 0
            && !matches!(
                std::io::Error::last_os_error().kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
            ))
}

fn sent(m: Sent, elapsed: Duration) -> Value {
    let mut v = json!({"id": m.id, "repeat": m.repeat, "note": m.note});
    if let Some(Value::Object(f)) = m.facts {
        v.as_object_mut().unwrap().extend(f);
    }
    if let Some(l) = v.as_object_mut().unwrap().remove("left") {
        v["left_ms"] = json!(
            l.as_i64()
                .map(|s| (s * 1000 - i64::from(elapsed.subsec_millis())).max(0))
        );
    }
    v
}

fn call(
    s: &Shared,
    peer: &peer::Peer,
    c: &Arc<UnixStream>,
    link: &mut clients::Link,
    v: &str,
    method: &str,
    p: Value,
) -> Result<Value, Refusal> {
    // While the major is 0 a minor version may change what something means.
    if v != VERSION {
        return refuse(
            "invalid",
            format!("this broker speaks {VERSION}, not {v:?}. Use the same version on both sides"),
        );
    }
    if method == "changes.wait" {
        return changes::wait(s, peer, c, p);
    }
    let mut g = s.0.lock().unwrap_or_else(limits::poisoned);
    let now = g.now();
    g.b.advance(now)?;
    let who = g.b.caller(&peer.chain)?;
    // The person is at a terminal. A program without one, such as a detached helper, does not act for them.
    let person = || {
        if peer.tty {
            Ok(())
        } else {
            refuse(
                "denied",
                "only the person can do this, in their own terminal",
            )
        }
    };
    let sid = || {
        if let Caller::Agent { session, .. } = &who {
            Ok(session.clone())
        } else {
            refuse("denied", "this is for programs that a client app started")
        }
    };
    let id = || p["id"].as_str().unwrap_or("").to_string();
    let seen = || match &p["findings"] {
        Value::Null => Ok(None),
        n => n.as_u64().map(Some).ok_or(Refusal {
            code: "invalid",
            why: "findings is the number of findings that were shown".into(),
        }),
    };
    let attempt = || match &p["attempt"] {
        Value::Null => Ok(None),
        n => n.as_u64().filter(|n| *n > 0).map(Some).ok_or(Refusal {
            code: "invalid",
            why: "attempt is a whole number from 1".into(),
        }),
    };
    let r = match method {
        method if method.starts_with("client.") => {
            // Check the original ancestry as well as the current one in client_admin().
            if who != Caller::Operator {
                return refuse("denied", "an agent cannot act as a paired client");
            }
            g.client_admin(peer, c, link, method, p)?
        }
        "session.open" => {
            person()?;
            let first = peer.chain[0];
            g.b.open_with_reach(&who, &read(p.clone())?, first, now, p.get("reach"))?
        }
        "session.last" => json!(g.b.last_ref(
            p["name"].as_str().unwrap_or(""),
            p["host"].as_str().unwrap_or("")
        )?),
        "session.ref" => {
            g.b.set_ref(
                &sid()?,
                p["ref"].as_str().filter(|r| !r.is_empty()).ok_or(Refusal {
                    code: "invalid",
                    why: "`ref` is missing".into(),
                })?,
                now,
            )?;
            Value::Null
        }
        "session.state" => {
            g.b.set_state(&sid()?, p["state"].as_str().unwrap_or(""))?;
            Value::Null
        }
        "session.end" => {
            g.b.end_session(&sid()?, now)?;
            Value::Null
        }
        "message.send" => {
            let sender = match who {
                Caller::Operator => link.sender(c, peer.chain[0], &g.b)?,
                agent => agent,
            };
            sent(
                g.b.send(&sender, read_draft(&sender, p)?, now)?,
                g.time.last,
            )
        }
        "delivery.take" => {
            let sid = sid()?;
            let point = read(p["point"].clone())?;
            // The limits count whole seconds of the broker's time; what has passed of the present one is no longer left.
            let part = i64::from(g.time.last.subsec_millis());
            g.b.take(&sid, point, now)?.map(|t| json!({"items": t.items.iter().map(|i| { let mut v = i.what.clone(); v["text"] = json!(i.text); v["receipt"] = json!(i.receipt); v["left_ms"] = json!(i.left.map(|s| s * 1000 - part)); v }).collect::<Vec<_>>()})).unwrap_or_default()
        }
        "delivery.confirm" => {
            g.b.confirm(
                &sid()?,
                &read::<Vec<(i64, i64)>>(p["receipt"].clone())?,
                now,
            )?;
            Value::Null
        }
        "delivery.release" => {
            g.b.release(
                &sid()?,
                &read::<Vec<(i64, i64)>>(p["receipt"].clone())?,
                now,
            )?;
            Value::Null
        }
        "delivery.wait" => {
            let sid = sid()?;
            let until = em_clock::elapsed()
                + Duration::from_secs(
                    p["seconds"]
                        .as_u64()
                        .unwrap_or(30)
                        .min(limits::WAIT_SECONDS),
                );
            let only_idle = p["only_idle"].as_bool().unwrap_or(false);
            let mine = {
                let n = g.waiters.entry(sid.clone()).or_default();
                *n += 1;
                *n
            };
            loop {
                if g.waiters[&sid] != mine {
                    return Ok(json!({"pending": null, "replaced": true}));
                }
                let now = g.now();
                if let Some(x) = g.b.pending(&sid, only_idle, now)? {
                    return Ok(
                        json!({"pending": match x { Point::Idle => "idle", _ => "working" }}),
                    );
                }
                if em_clock::elapsed() >= until || hung_up(c) {
                    return Ok(json!({"pending": null}));
                }
                g =
                    s.1.wait_timeout(g, Duration::from_secs(1))
                        .unwrap_or_else(limits::poisoned)
                        .0;
            }
        }
        "participants.list" => g.b.participants(&who, p["include_reach"] == true)?,
        "requests.list" => {
            // Counted by the broker, so that a changed clock does not make a request look younger.
            let mut l = g.b.requests(&who, p["all"].as_bool().unwrap_or(false))?;
            for r in l.as_array_mut().into_iter().flatten() {
                for (age, from) in [("age_s", "sent_at"), ("attempt_age_s", "asked_at")] {
                    r[age] = json!(now - r[from].as_i64().unwrap_or(now));
                }
            }
            l
        }
        "messages.list" => {
            g.b.messages(&who, &read(if p.is_null() { json!({}) } else { p })?)?
        }
        "request.checked" => {
            g.b.checked(
                &who,
                &id(),
                attempt()?,
                p["key"].as_str().unwrap_or(""),
                p["found"].as_str().unwrap_or(""),
                p["note"].as_str().unwrap_or(""),
                now,
            )?;
            Value::Null
        }
        "request.retry" => {
            person()?;
            g.b.retry(&who, &id(), attempt()?, seen()?, now)?;
            Value::Null
        }
        "request.close" => {
            person()?;
            g.b.close(&who, &id(), attempt()?, seen()?, now)?;
            Value::Null
        }
        m => return refuse("unknown_method", format!("no method `{m}`. Check the name")),
    };
    drop(g);
    s.1.notify_all();
    Ok(r)
}

// A history participant has a restricted draft. Keep the existing session
// decoder compatible with adapters that supply extra fields.
fn read_draft(sender: &Caller, p: Value) -> Result<Draft, Refusal> {
    if matches!(sender, Caller::History { .. })
        && !p.as_object().is_some_and(|obj| {
            obj.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "id" | "kind"
                        | "to"
                        | "parts"
                        | "reply_to"
                        | "timing"
                        | "deliver_within_s"
                        | "expires_in_s"
                )
            })
        })
    {
        return refuse("invalid", "unsupported field for a history participant");
    }
    read(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The clock is set back and forward, the computer sleeps, the broker stops and starts, the computer restarts, in any
    /// order. As long as the computer does not restart, exactly what passes is counted, to the millisecond. After a restart
    /// what has passed in it is counted, never more than has passed in truth, and the broker knows that it does not know.
    #[test]
    fn time_is_kept_through_any_order_of_events() {
        for seed in 1..=20_000u64 {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut pick = |n: i64| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x % n as u64) as i64
            };
            const T: i64 = 1_000_000_000;
            let (mut truth, mut wall, mut up, mut boot) = (T, T, 500_000, 0);
            let mut log = vec![];
            let named = seed % 4 != 0; // not every system names its starts
            let start = |kept: &Option<Checkpoint>, latest: i64, boot: i64, wall: i64, up: i64| {
                Time::new(
                    latest / 1000,
                    kept.clone(),
                    if named {
                        boot.to_string()
                    } else {
                        String::new()
                    },
                    of(wall),
                    of(up),
                )
            };
            let mut t = start(&None, 0, boot, wall, up).0;
            let mut kept = t.due();
            t.kept = kept.clone();
            let mut latest = 0;
            for _ in 0..14 {
                let (what, most) = (pick(8), [900, 9_000, 4_000_000][pick(3) as usize]);
                let n = 1 + pick(most);
                log.push((what, n));
                let part = 1 + n % 3;
                let (before, was, ran) = (ms(t.last), truth, up);
                let sure = kept.as_ref().unwrap().elapsed;
                match what {
                    0 => wall -= n,
                    1 => wall += n,
                    2 => wall += (truth - wall) / part, // set right, in part or whole
                    3 | 4 => {
                        wall += n;
                        truth += n;
                        up += n;
                    } // asleep or awake
                    _ => {
                        // the broker is off, in the last case because the computer restarts; the clock may be set meanwhile
                        wall += n;
                        truth += n;
                        match n % 4 {
                            0 => wall += (truth - wall) / part,
                            1 => wall -= 3_600_000 / part,
                            2 => wall += 3_600_000 / part,
                            _ => {}
                        }
                        if what == 7 {
                            boot += 1;
                            up = pick(n + 1);
                        } else {
                            up += n;
                        }
                        let (x, sure) = start(&kept, latest, boot, wall, up);
                        assert_eq!(sure, named && what != 7, "seed {seed}: {log:?}");
                        t = x;
                    }
                }
                t.step(of(wall), of(up));
                if let Some(c) = t.due() {
                    t.kept = Some(c.clone());
                    kept = Some(c);
                }
                let (counted, passed) = (ms(t.last) - before, truth - was);
                if n % 5 == 0 {
                    latest = ms(t.last);
                }
                if what != 7 {
                    assert_eq!(counted, passed, "seed {seed}: {log:?}");
                    continue;
                }
                let gone = 60_000; // since the last checkpoint
                if !named && up >= sure {
                    // it may or may not have restarted; what is certain
                    assert!(
                        (up - ran..=passed).contains(&counted),
                        "seed {seed}: {passed} ms passed, {counted} counted. {log:?}"
                    );
                    continue;
                }
                assert!(
                    counted >= up - gone,
                    "seed {seed}: {up} ms after the restart, {counted} counted. {log:?}"
                );
                assert!(
                    counted <= passed,
                    "seed {seed}: {passed} ms passed, {counted} counted. {log:?}"
                ); // whatever the clock shows
            }
        }
    }
}
