//! Simulated agents that forget, repeat, vanish and answer at random. After every step the guarantees of specs/11 are checked.
//! EM_SEEDS=n runs more worlds, from EM_FIRST on; EM_SEED=n runs one of them again.
use em_broker::*;
use em_protocol::{Kind, Part, Timing};
use std::collections::{HashMap, HashSet};

struct Rng(u64);
impl Rng { fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 } fn to(&mut self, n: usize) -> usize { (self.next() >> 11) as usize % n } fn one_in(&mut self, n: usize) -> bool { self.to(n) == 0 } }
struct Dir(std::path::PathBuf);
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
#[derive(Clone)]
struct Run { session: String, pid: i64, conversation: String }
#[derive(Default)]
struct Request { retries: u64, to: String, task: bool, seen_by: HashSet<String>, sessions: HashSet<String>, given_back: i64, end: Option<String> }
struct Sim { b: Broker, dir: Dir, r: Rng, now: i64, pid: i64, live: Vec<Option<Run>>, last: Vec<String>, receipts: Vec<(usize, String, Vec<(i64, i64)>)>, claims: HashSet<(i64, i64)>, requests: HashMap<String, Request>, order: Vec<String>, n: usize, log: Vec<String> }
fn name(i: usize) -> String { format!("a{i}") }

impl Sim {
    fn new(seed: u64) -> Sim {
        let d = Dir(std::env::temp_dir().join(new_id("em-sim-"))); std::fs::create_dir_all(&d.0).unwrap(); let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1); for _ in 0..5 { r.next(); }
        let n = 2 + r.to(4); let b = Broker::open(&d.0.join("em.db")).unwrap();
        let mut s = Sim { b, dir: d, r, now: 1000, pid: 0, live: vec![None; n], last: vec![String::new(); n], receipts: vec![], claims: HashSet::new(), requests: HashMap::new(), order: vec![], n, log: vec![] };
        for i in 0..n { s.start(i, true); } s
    }
    fn who(&self, i: usize) -> Option<Caller> { self.live[i].as_ref().map(|r| Caller::Agent { session: r.session.clone(), name: name(i) }) }
    fn start(&mut self, i: usize, fresh: bool) {
        self.pid += 1; let conversation = if fresh || self.last[i].is_empty() { format!("c{}", self.pid) } else { self.last[i].clone() };
        // Some hosts tell the conversation's id only after the start.
        let late = fresh && self.r.one_in(2);
        let v = self.b.open_session(&Caller::Operator, &Open { name: name(i), host: "sim".into(), project: "/p".into(), host_ref: (!late).then(|| conversation.clone()), tasks_from: (0..self.n).map(name).collect() }, (self.pid, self.pid), self.now).unwrap();
        let session = v["session"].as_str().unwrap().to_string(); if late { self.b.set_ref(&session, &conversation, 0).unwrap(); } self.b.set_state(&session, "idle").unwrap();
        self.last[i] = conversation.clone(); self.live[i] = Some(Run { session, pid: self.pid, conversation });
    }
    fn attempt(&self, id: &str) -> u64 { self.requests[id].retries + 1 }
    fn send(&mut self, i: usize, kind: Kind, to: Vec<String>, about: Option<String>) {
        let Some(w) = self.who(i) else { return }; let k = self.now * 1000 + self.r.to(1000) as i64;
        let d_attempt = about.as_ref().filter(|_| kind.needs_target() && kind != Kind::Cancel).map(|q| self.attempt(q));
        let d = Draft { id: None, to: to.clone(), kind, parts: vec![if kind == Kind::Decline { Part::Data { data: serde_json::json!({"reason": "unsafe"}), media_type: None } } else { Part::Text { text: format!("t{k}") } }], reply_to: about, timing: if self.r.one_in(4) { Timing::TurnEnd } else { Timing::Soon }, expires_in_s: (kind.is_request() && self.r.one_in(3)).then_some(60), deliver_within_s: (!kind.needs_target() && self.r.one_in(4)).then_some(3 + self.r.to(60) as u64), start_within_s: (kind == Kind::Task && self.r.one_in(3)).then_some(3 + self.r.to(60) as u64), attempt: d_attempt };
        if let Ok(s) = self.b.send(&w, d, self.now) { if kind.is_request() && !s.repeat { self.order.push(s.id.clone()); self.requests.insert(s.id, Request { to: to[0].clone(), task: kind == Kind::Task, ..Default::default() }); } }
    }
    fn take(&mut self, i: usize, p: Point) -> Option<String> {
        let run = self.live[i].clone()?; let t = self.b.take(&run.session, p, self.now).unwrap()?;
        for c in &t.receipt { assert!(self.claims.insert(*c), "claim {c:?} was given out twice"); }
        for id in t.text.split("<peer_message id=\"").skip(1).map(|x| x.split('"').next().unwrap().to_string()) {
            let Some(q) = self.requests.get_mut(&id) else { continue };
            assert_eq!(q.to, name(i), "{id} went to somebody else"); assert!(q.end.is_none(), "{id} was given although it is closed");
            if q.task { assert!(q.sessions.is_empty() || q.sessions.contains(&run.session), "the task {id} was repeated after an interruption without the person: {}", self.b.requests(&Caller::Operator, true).unwrap().as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()["history"]); }
            assert!(q.seen_by.is_empty() || q.seen_by.contains(&run.conversation), "{id} was given to another conversation without the person: {}", self.b.requests(&Caller::Operator, true).unwrap().as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()["history"]);
            q.seen_by.insert(run.conversation.clone()); q.sessions.insert(run.session.clone());
        }
        self.receipts.push((i, run.session, t.receipt)); Some(t.text)
    }
    fn step(&mut self) {
        let i = self.r.to(self.n); let any = |s: &mut Sim| (!s.order.is_empty()).then(|| { let n = s.order.len(); let k = n - 1 - s.r.to(n.min(12)); s.order[k].clone() });
        let a = self.r.to(20);
        match a {
            0..=2 => { let j = (i + 1 + self.r.to(self.n - 1)) % self.n; let k = [Kind::Ask, Kind::Ask, Kind::Task, Kind::Inform][self.r.to(4)]; let about = if self.r.one_in(2) { any(self) } else { None }; self.send(i, k, vec![name(j)], about); }
            3..=8 => { let p = [Point::Working, Point::TurnEnd, Point::Idle, Point::Inbox][self.r.to(4)]; self.take(i, p); if !self.r.one_in(4) { if let Some((_, s, c)) = self.receipts.last().cloned() { self.b.confirm(&s, &c, self.now).unwrap(); } } }
            9 => if !self.receipts.is_empty() { let k = self.r.to(self.receipts.len()); let (_, s, c) = self.receipts[k].clone(); self.old_confirm(&s, &c); }
            10..=13 => if let Some(q) = any(self) { let k = [Kind::Reply, Kind::Done, Kind::Failed, Kind::Decline, Kind::Accept, Kind::Progress, Kind::Progress, Kind::Cancel][self.r.to(8)]; self.send(i, k, vec![], Some(q)); }
            14 => { if let Some(r) = self.live[i].take() { let gone = r.pid; self.b.tick(self.now, |p, _| p != gone).unwrap(); } }
            15 => {
                if self.live[i].is_none() { let f = self.r.one_in(2); self.start(i, f); }
                else if self.r.one_in(4) { // the conversation is cleared inside the running program
                    self.pid += 1; let c = format!("c{}", self.pid); let run = self.live[i].as_mut().unwrap(); run.conversation = c.clone(); self.last[i] = c.clone(); let s = run.session.clone(); self.b.set_ref(&s, &c, self.now).unwrap();
                }
            }
            16 => { let dt = [1, 3, 6, 40, 70][self.r.to(5)]; self.now += dt; self.b.tick(self.now, |_, _| true).unwrap(); }
            17 => if let Some(q) = any(self) { let n = self.attempt(&q); if self.b.retry(&Caller::Operator, &q, Some(n), None, self.now).is_ok() { assert!(self.b.retry(&Caller::Operator, &q, Some(n), None, self.now).is_err(), "one decision counted twice"); let x = self.requests.get_mut(&q).unwrap(); x.retries += 1; x.seen_by.clear(); x.sessions.clear(); } }
            18 => if self.r.one_in(4) { if let Some(q) = any(self) { let _ = self.b.close(&Caller::Operator, &q, Some(self.attempt(&q)), None, self.now); } }
            _ => { let empty = Broker::open(&self.dir.0.join("em.db")).unwrap(); self.b = empty; } // the broker is started again
        }
        self.log.push(format!("{} agent {i} action {a}", self.now)); self.check();
    }
    /// An acknowledgement that may be older than a later claim. Only the newest claim of its session may count, or any while the person has the request (em/0.3, D6).
    fn old_confirm(&mut self, s: &str, c: &[(i64, i64)]) {
        let db = rusqlite::Connection::open(self.dir.0.join("em.db")).unwrap();
        let row = |seq: i64| db.query_row("SELECT state,claim_gen,claimed_by FROM deliveries WHERE message_seq=?", [seq], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?))).unwrap();
        let person = |seq: i64| db.query_row("SELECT COUNT(*) FROM obligations WHERE message_seq=? AND state IN ('uncertain','escalated')", [seq], |r| r.get::<_, i64>(0)).unwrap() == 1;
        let before: Vec<_> = c.iter().map(|x| row(x.0)).collect(); self.b.confirm(s, c, self.now).unwrap();
        for ((seq, g), was) in c.iter().zip(before) { let valid = was == ("claimed".into(), *g, Some(s.to_string())); let is = row(*seq); if is.0 == was.0 && person(*seq) && !valid { continue; } assert_eq!(is.0 != was.0, valid || person(*seq), "acknowledgement {g} of message {seq} on {was:?} gave {is:?}"); }
    }
    fn check(&mut self) {
        for r in self.b.requests(&Caller::Operator, true).unwrap().as_array().unwrap() {
            let id = r["id"].as_str().unwrap(); let q = self.requests.get_mut(id).unwrap(); let state = r["state"].as_str().unwrap(); let ev: Vec<&str> = r["history"].as_array().unwrap().iter().map(|e| e["event"].as_str().unwrap()).collect();
            if let Some(end) = &q.end { assert_eq!(end, state, "{id} was closed and changed"); }
            let ends = ["answered", "failed", "declined", "expired", "cancelled"]; if ends.contains(&state) { assert_eq!(*ev.last().unwrap(), state); assert_eq!(ev.iter().filter(|e| ends.contains(e)).count(), 1, "{id} closed once"); q.end = Some(state.into()); }
            let (mut back, mut progress, mut asked, mut checks) = (0, 0, 0, 0); q.given_back = 0; for e in &ev { match *e { "reminded" | "restored" => { back += 1; assert!(back <= 2, "{id} was given back {back} times: {ev:?}"); } "check_reminded" => { asked += 1; assert!(asked <= 2, "{id}: asked about too often: {ev:?}"); } "check" => { checks += 1; assert!(checks <= 1, "{id}: asked by two: {ev:?}"); } "retried" => { back = 0; asked = 0; checks = 0; } "progress" => { back = 0; progress += 1; } _ => {} } } assert!(progress <= 5);
        }
    }
    /// Everybody is present, reads what comes and never answers. Each request must then end or reach the person, and all must come to rest.
    fn settle(&mut self) {
        for i in 0..self.n { if self.live[i].is_none() { self.start(i, false); } }
        let mut rounds = 0; loop {
            let mut any = false; for i in 0..self.n { let run = self.live[i].clone().unwrap(); let p = if self.b.pending(&run.session, true, self.now).unwrap().is_some() { Point::Idle } else { Point::TurnEnd }; if self.take(i, p).is_some() { any = true; let c = self.receipts.last().unwrap().2.clone(); self.b.confirm(&run.session, &c, self.now).unwrap(); } }
            self.now += 60; self.b.tick(self.now, |_, _| true).unwrap(); self.check(); rounds += 1; any |= self.live.iter().flatten().any(|l| self.b.pending(&l.session, true, self.now).unwrap().is_some()); if !any && rounds > 32 { break; } assert!(rounds < 400, "it does not come to rest");
        }
        // Every request that is still open leads, through the questions it waits for, to one that the person has been given.
        let db = rusqlite::Connection::open(self.dir.0.join("em.db")).unwrap();
        for r in self.b.requests(&Caller::Operator, false).unwrap().as_array().unwrap() {
            let (mut seq, mut hops) = (db.query_row("SELECT seq FROM messages WHERE id=?", [r["id"].as_str().unwrap()], |x| x.get::<_, i64>(0)).unwrap(), 0);
            loop {
                let (state, next) = db.query_row("SELECT state,waits_for FROM obligations WHERE message_seq=?", [seq], |x| Ok((x.get::<_, String>(0)?, x.get::<_, Option<i64>>(1)?))).unwrap();
                if ["escalated", "uncertain"].contains(&state.as_str()) { break; }
                assert!(state == "open" || state == "accepted", "it waits for something finished: {r}"); seq = next.unwrap_or_else(|| panic!("nobody will ever hear of {r}")); hops += 1; assert!(hops <= 9, "a circle of waiting: {r}");
            }
        }
        for l in self.live.iter().flatten() { assert_eq!(self.b.pending(&l.session, true, self.now).unwrap(), None); }
    }
}
#[test] fn the_guarantees_hold_in_random_worlds() {
    let env = |k: &str| std::env::var(k).ok().and_then(|x| x.parse::<u64>().ok()); let seeds: Vec<u64> = env("EM_SEED").map(|s| vec![s]).unwrap_or_else(|| { let first = env("EM_FIRST").unwrap_or(1); (first..first + env("EM_SEEDS").unwrap_or(40)).collect() });
    let work = std::sync::Mutex::new(seeds.into_iter()); let bad = std::sync::Mutex::new(vec![]);
    std::thread::scope(|t| for _ in 0..4 { t.spawn(|| loop { let Some(seed) = ({ let x = work.lock().unwrap().next(); x }) else { return };
        let r = std::panic::catch_unwind(|| { let mut s = Sim::new(seed); for _ in 0..250 { s.step(); } s.settle(); });
        if let Err(e) = r { bad.lock().unwrap().push((seed, e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|x| x.to_string())).unwrap_or_default())); } }); });
    let bad = bad.into_inner().unwrap(); assert!(bad.is_empty(), "{} worlds broke a guarantee, for example {:?}", bad.len(), &bad[..bad.len().min(4)]);
}
