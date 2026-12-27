//! Circles of waiting, crashes in the middle of a write, and claims at the same moment. No model is used.
use em_broker::*;
use em_protocol::{Kind, Part, Timing};
use std::{collections::HashSet, io::{BufRead, BufReader}, process::{Command, Stdio}};

struct Dir(std::path::PathBuf);
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn dir() -> Dir { let d = std::env::temp_dir().join(new_id("em-fault-")); std::fs::create_dir_all(&d).unwrap(); Dir(d) }
fn draft(kind: Kind, to: &str, text: &str, about: Option<&str>) -> Draft { Draft { id: None, to: if to.is_empty() { vec![] } else { vec![to.into()] }, kind, parts: vec![Part::Text { text: text.into() }], reply_to: about.map(Into::into), timing: Timing::Soon, expires_in_s: None, deliver_within_s: None, start_within_s: None, attempt: None } }
struct Ring { b: Broker, _d: Dir, s: Vec<(String, Caller)>, now: i64 }
impl Ring {
    fn new(n: usize) -> Ring {
        let d = dir(); let b = Broker::open(&d.0.join("em.db")).unwrap(); let names: Vec<String> = (0..n).map(|i| format!("a{i}")).collect();
        let s = (0..n).map(|i| { let v = b.open_session(&Caller::Operator, &Open { name: names[i].clone(), host: "t".into(), project: "/p".into(), host_ref: Some(format!("c{i}")), tasks_from: names.clone() }, (i as i64 + 10, 1), 0).unwrap(); let s = v["session"].as_str().unwrap().to_string(); b.set_state(&s, "idle").unwrap(); (s.clone(), Caller::Agent { session: s, name: names[i].clone() }) }).collect();
        Ring { b, _d: d, s, now: 0 }
    }
    fn read(&self, i: usize) -> Option<String> { let t = self.b.take(&self.s[i].0, Point::TurnEnd, self.now).unwrap()?; self.b.confirm(&self.s[i].0, &t.receipt, self.now).unwrap(); Some(t.text) }
    fn ask(&self, kind: Kind, i: usize, about: Option<&str>) -> Result<String, &'static str> { let to = format!("a{}", (i + 1) % self.s.len()); self.b.send(&self.s[i].1, draft(kind, &to, &format!("from {i} about {about:?}"), about), self.now).map(|s| s.id).map_err(|e| e.code) }
    fn states(&self) -> Vec<String> { self.b.requests(&Caller::Operator, true).unwrap().as_array().unwrap().iter().map(|r| r["state"].as_str().unwrap().to_string()).collect() }
    /// Everybody reads and says nothing more, until nothing moves. Returns how many texts that took.
    fn silence(&mut self) -> usize { let (mut n, mut quiet) = (0, 0); while quiet < 3 { let k = (0..self.s.len()).filter(|i| self.read(*i).is_some()).count(); n += k; quiet = if k == 0 { quiet + 1 } else { 0 }; self.now += 10; self.b.tick(self.now, |_, _| true).unwrap(); assert!(n < 200, "no end"); } n }
    /// a0 asks a1, who first needs a2, and so on until somebody needs a0.
    fn close_the_circle(&self, kind: Kind) -> Vec<String> { let mut ids = vec![self.ask(kind, 0, None).unwrap()]; for i in 1..self.s.len() { self.read(i); ids.push(self.ask(kind, i, Some(&ids[i - 1])).unwrap()); } ids }
}
#[test] fn a_circle_resolves_when_the_first_agent_answers_while_it_waits() {
    for n in [2, 3, 5] {
        let r = Ring::new(n); let ids = r.close_the_circle(Kind::Ask);
        for i in 1..n { assert_eq!(r.read(i), None, "agent {i} may rest while it waits"); }
        assert!(r.read(0).unwrap().contains(&ids[n - 1]), "a0 is asked although its own question is open");
        for i in (0..n).rev() { let debtor = (i + 1) % n; r.b.send(&r.s[debtor].1, draft(Kind::Reply, "", &format!("part {i}"), Some(&ids[i])), 1).unwrap(); let t = r.read(i).unwrap(); assert!(t.contains(&format!("part {i}"))); if i > 0 { assert!(t.contains("still open") && t.contains(&ids[i - 1]), "with the request it was needed for"); } }
        assert!(r.states().iter().all(|s| s == "answered"), "{n}");
    }
}
#[test] fn a_circle_in_which_nobody_answers_ends_with_the_person_or_the_clock() {
    for n in [2, 3, 5] {
        let mut r = Ring::new(n); r.close_the_circle(Kind::Ask); let texts = r.silence(); assert!(texts <= 3 + n, "{n}: {texts} texts");
        let s = r.states(); assert_eq!((s.iter().filter(|x| *x == "escalated").count(), s.iter().filter(|x| *x == "open").count()), (1, n - 1), "one question for the person, not {n}");
        r.now += 1800; r.b.tick(r.now, |_, _| true).unwrap(); r.silence(); assert!(!r.states().contains(&"open".into()), "{:?}", r.states());
    }
}
#[test] fn a_circle_of_tasks_waits_for_the_person_and_goes_on_from_there() {
    for n in [2, 3, 5] {
        let mut r = Ring::new(n); let ids = r.close_the_circle(Kind::Task); r.silence(); r.now += 100_000; r.b.tick(r.now, |_, _| true).unwrap(); assert_eq!(r.states().iter().filter(|s| *s == "open").count(), n - 1, "tasks have no clock");
// The person closes one link; the one before it is given back to its agent, who is again silent; and so on.
        for k in (0..n).rev() { let q = &ids[k]; let find = || r.b.requests(&Caller::Operator, true).unwrap().as_array().unwrap().iter().find(|x| x["id"] == q.as_str()).unwrap()["state"].as_str().unwrap().to_string(); assert_eq!(find(), "escalated", "{n}: link {k}"); r.b.close(&Caller::Operator, q, None, None, r.now).unwrap(); r.silence(); }
        assert!(r.states().iter().all(|s| s == "cancelled"));
    }
}
#[test] fn agents_that_only_ask_back_run_into_the_hop_limit() {
    for n in [2, 3, 5] {
        let mut r = Ring::new(n); let (mut id, mut i, mut sent) = (r.ask(Kind::Ask, 0, None).unwrap(), 1, 1);
        let end = loop { r.read(i % n); match r.ask(Kind::Ask, i % n, Some(&id)) { Ok(x) => { id = x; sent += 1; } Err(e) => break e } i += 1; r.now += 5; };
        assert_eq!((end, sent), ("hop_limit", 9)); r.silence(); assert_eq!(r.states().iter().filter(|s| *s == "escalated").count(), 1); r.now += 1800; r.b.tick(r.now, |_, _| true).unwrap(); assert!(!r.states().contains(&"open".into()));
    }
}
#[test] fn many_claims_at_one_moment_give_each_message_once() {
    let r = Ring::new(2); let path = r._d.0.join("em.db"); let sid = r.s[1].0.clone(); for i in 0..15 { r.b.send(&r.s[0].1, draft(Kind::Inform, "a1", &format!("{i} {}", "x".repeat(3000)), None), 0).unwrap(); }
    let all_here = std::sync::Barrier::new(8);
    let all: Vec<(i64, i64)> = std::thread::scope(|t| { let h: Vec<_> = (0..8).map(|_| t.spawn(|| { let b = Broker::open(&path).unwrap(); let mut got = vec![]; all_here.wait(); while let Some(x) = b.take(&sid, Point::Inbox, 1).unwrap() { got.extend(x.receipt.clone()); } // Nobody has confirmed yet, so every claim is open while the others ask.
        all_here.wait(); for _ in 0..2 { b.confirm(&sid, &got, 1).unwrap(); } got })).collect(); h.into_iter().flat_map(|h| h.join().unwrap()).collect() });
    assert_eq!((all.len(), all.iter().map(|x| x.0).collect::<HashSet<_>>().len()), (15, 15)); assert!(r.b.take(&sid, Point::Inbox, 9).unwrap().is_none(), "all are confirmed");
}
/// Not a test by itself: the process that the next test kills. It says what was acknowledged.
#[test] fn writer() {
    let Ok(p) = std::env::var("EM_WRITER") else { return }; let b = Broker::open(std::path::Path::new(&p)).unwrap(); let me = |s: &str, n: &str| Caller::Agent { session: s.into(), name: n.into() };
    let sid: Vec<String> = { let c = rusqlite::Connection::open(&p).unwrap(); let mut q = c.prepare("SELECT id FROM sessions WHERE state<>'gone' ORDER BY agent").unwrap(); let r = q.query_map([], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect(); r };
    let t0 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    for i in 0.. { let now = t0 + i * 100; let q = b.send(&me(&sid[0], "a0"), draft(Kind::Task, "a1", &format!("{now}"), None), now).unwrap().id; println!("\nSENT {q}"); let t = b.take(&sid[1], Point::Inbox, now).unwrap().unwrap(); b.confirm(&sid[1], &t.receipt, now).unwrap(); b.send(&me(&sid[1], "a1"), draft(Kind::Done, "", "ok", Some(&q)), now).unwrap(); println!("\nDONE {q}"); }
}
#[test] fn a_kill_in_the_middle_of_a_write_leaves_all_or_nothing() {
    let r = Ring::new(2); let path = r._d.0.join("em.db"); let (mut sent, mut done) = (vec![], vec![]);
    // A slow computer has hardly begun to write by then, so it gets more time, the longer this takes.
    let mut k = 0u64; while k < 30 || (sent.len() < 150 && k < 300) { k += 1;
        let mut c = Command::new(std::env::current_exe().unwrap()).args(["writer", "--exact", "--nocapture"]).env("EM_WRITER", &path).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap(); let out = c.stdout.take().unwrap();
        let h = std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).collect::<Vec<_>>()); std::thread::sleep(std::time::Duration::from_micros(40_000 + k % 40 * 1_371 + k / 60 * 60_000)); c.kill().unwrap(); c.wait().unwrap();
        for l in h.join().unwrap() { if let Some(x) = l.strip_prefix("SENT ") { sent.push(x.to_string()); } if let Some(x) = l.strip_prefix("DONE ") { done.push(x.to_string()); } }
    }
    let b = Broker::open(&path).unwrap(); let c = rusqlite::Connection::open(&path).unwrap(); let n = |s: &str| c.query_row(s, [], |r| r.get::<_, i64>(0)).unwrap(); assert!(sent.len() > 100, "{} writes", sent.len());
    assert_eq!(c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    for q in &sent { assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE id=?", [q], |r| r.get::<_, i64>(0)).unwrap(), 1, "acknowledged and lost: {q}"); }
    for q in &done { assert_eq!(c.query_row("SELECT o.state FROM obligations o JOIN messages m ON m.seq=o.message_seq WHERE m.id=?", [q], |r| r.get::<_, String>(0)).unwrap(), "answered"); }
    assert_eq!(n("SELECT COUNT(*) FROM messages m WHERE kind='task' AND (NOT EXISTS(SELECT 1 FROM deliveries d WHERE d.message_seq=m.seq) OR NOT EXISTS(SELECT 1 FROM obligations o WHERE o.message_seq=m.seq) OR (SELECT COUNT(*) FROM obligation_events e WHERE e.message_seq=m.seq AND e.event='opened')<>1)"), 0);
    assert_eq!(n("SELECT COUNT(*) FROM messages m WHERE kind='done' AND NOT EXISTS(SELECT 1 FROM obligations o WHERE o.closed_by=m.seq AND o.state='answered')"), 0, "an answer without its closure"); drop(b);
}
/// The store fails at each step of one write in turn, so that this does not depend on when a kill happens to arrive.
#[test] fn a_write_that_fails_at_any_step_leaves_nothing() {
    let r = Ring::new(2); let c = rusqlite::Connection::open(r._d.0.join("em.db")).unwrap(); let n = |t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
    let tables = ["messages", "deliveries", "obligations", "obligation_events"]; let all = || tables.map(n);
    for t in tables {
        c.execute_batch(&format!("CREATE TRIGGER fail BEFORE INSERT ON {t} BEGIN SELECT RAISE(ABORT, 'the disk is full'); END")).unwrap(); let before = all();
        assert!(r.ask(Kind::Task, 0, None).is_err(), "{t}: the sender must not be told that it is stored"); assert_eq!(all(), before, "something remained after a failure at {t}"); c.execute_batch("DROP TRIGGER fail").unwrap();
    }
    r.ask(Kind::Task, 0, None).unwrap(); assert_eq!(all(), [1; 4], "and afterwards it works again");
}
