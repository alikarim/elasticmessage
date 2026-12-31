//! The real programs with a clock that the test sets. The time of day and the time that has passed move apart from each
//! other, so a sleeping computer, a restart and a corrected clock can be played exactly, whatever the speed of the computer.
//!     cargo test -p em --features test-clock --test clock
mod world;
#[path = "world/pairing.rs"]
mod pairing;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use world::*;

struct Timed {
    w: World,
    file: PathBuf,
    wall: i64,
    passed: i64,
    awake: i64,
    boot: i64,
}
impl Timed {
    fn empty() -> Self {
        let mut w = World::new();
        let file = w.file("clock");
        w.vars.push(("EM_TEST_CLOCK", file.clone()));
        let t = Self { w, file, wall: 1_800_000_000, passed: 5000, awake: 1000, boot: 1 };
        t.write();
        t
    }
    /// Two agents. The clock stands still.
    fn new() -> Timed {
        let mut t = Self::empty();
        t.w.start("a", &[]);
        t.w.start("b", &["--tasks-from", "a"]);
        t.pass(1);
        t
    }
    fn write(&self) { let new = self.file.with_extension("new"); std::fs::write(&new, format!("{} {} {} {}", self.wall * 1000, self.passed * 1000, self.awake * 1000, self.boot)).unwrap(); std::fs::rename(new, &self.file).unwrap(); }
    /// Somebody sets the computer's clock: only the time of day changes.
    fn jump(&mut self, s: i64) { self.wall += s; self.write(); }
    /// The computer sleeps: time passes, and no program runs.
    fn sleep(&mut self, s: i64) { self.settled(); self.wall += s; self.passed += s; self.write(); }
    /// Time passes, at least a second. Returns when the broker has done what was due.
    fn pass(&mut self, s: i64) {
        assert!(s > 0); self.settled(); self.wall += s; self.passed += s; self.awake += s; self.write(); self.settled();
    }
    /// The broker has done all that is due and waits. Only then may time pass.
    fn settled(&self) { let own = self.file.with_extension(self.w.broker().to_string()); assert!(until(20, || std::fs::read_to_string(&own).is_ok_and(|x| x == (self.awake * 1000).to_string())), "the broker does not follow the clock"); }
    /// The computer restarts: what has passed begins again. The time of day goes on by `off`, or back.
    fn restart(&mut self, off: i64) { self.restart_late(off, 0); }
    /// The same, and the next broker starts only so many seconds after the computer.
    fn restart_late(&mut self, off: i64, up: i64) { self.replace(|t| { t.wall += off + up; t.passed = up; t.awake = up; t.boot += 1; }); }
    /// Only the broker stops, for so many seconds. Meanwhile somebody sets the clock by `set`.
    fn without_broker(&mut self, s: i64, set: i64) { self.replace(|t| { t.wall += s + set; t.passed += s; t.awake += s; }); }
    /// The old broker is halted before the time moves and ended after it: a client may start the next one at once.
    fn replace(&mut self, what: impl Fn(&mut Timed)) {
        self.settled(); let p = self.w.broker(); unsafe { libc::kill(p, libc::SIGSTOP); } what(self); self.write(); unsafe { libc::kill(p, libc::SIGKILL); }
        assert!(until(10, || unsafe { libc::kill(p, 0) } != 0)); assert!(until(20, || self.w.status()["agents"].is_array() && self.w.broker() != p), "no new broker"); self.settled();
    }
    /// A call as this agent, straight to the broker.
    fn call(&self, who: &str, method: &str, params: Value) -> Value { let r = self.reply(who, method, params); assert!(r["error"].is_null(), "{r}"); r["result"].clone() }
    fn reply(&self, who: &str, method: &str, params: Value) -> Value {
        let f = self.w.file(&em_protocol::new_id("q")); std::fs::write(&f, json!({"v": "em/0.3", "id": 1, "method": method, "params": params}).to_string() + "\n").unwrap();
        serde_json::from_str(&self.w.run(who, &format!("{NC} {}/broker.sock < {}", self.w.home(), f.display()))).unwrap()
    }
    fn send(&self, kind: &str, text: &str, life: Option<u32>) -> String { let mut p = json!({"kind": kind, "to": ["b"], "parts": [{"type": "text", "text": text}]}); if let Some(l) = life { p["expires_in_s"] = json!(l); } self.call("a", "message.send", p)["id"].as_str().unwrap().into() }
    fn take(&self) -> Value { self.call("b", "delivery.take", json!({"point": "inbox"})) }
    fn state(&self, id: &str) -> String { self.w.status()["requests"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()["state"].as_str().unwrap().into() }
}

#[test] fn this_program_is_the_test_build() { let program = std::fs::read(EM).unwrap(); let word = b"EM_TEST_CLOCK"; assert!(program.windows(word.len()).any(|w| w == word)); }
#[test] fn a_request_lives_exactly_as_long_as_it_says() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(60)); t.pass(59); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
#[test] fn an_unconfirmed_message_is_free_again_after_exactly_five_seconds() {
    let mut t = Timed::new(); t.send("inform", "hello", None); assert!(t.take()["items"][0]["text"].as_str().unwrap().contains("hello"));
    t.pass(4); assert!(t.take().is_null()); t.pass(1); assert!(t.take()["items"][0]["text"].as_str().unwrap().contains("hello"));
}
/// The program that reads for the agent uses the same clock as the broker.
#[test] fn a_long_request_that_expires_while_it_is_kept_is_not_shown() {
    let mut t = Timed::new(); let q = t.send("ask", &"1😀".repeat(4000), Some(60)); assert!(t.w.hook("b", "tool").contains("`inbox`")); t.pass(60); assert_eq!(t.state(&q), "expired");
    let got = t.w.tool("b", "inbox", json!({})); assert!(!got.contains("1😀1😀") && got.contains("Do not act on"), "{got}");
}
#[test] fn after_sleep_a_request_has_expired_for_whoever_looks_first() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(60)); t.sleep(3600); assert_eq!(t.state(&q), "expired", "whoever looks finds it over (em/0.3, T1)");
}
/// em/0.3, T4: how long the computer was off, nobody knows, whatever its clock shows. Only what has surely passed counts.
#[test] fn the_time_off_is_not_guessed_after_a_restart() {
    let mut t = Timed::new(); let q = t.send("ask", "y", Some(120)); t.pass(60); /* now it is stored how much has passed */ t.restart(120); assert_eq!(t.state(&q), "open"); t.pass(59); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// T4: what still had a delivery or start limit to meet is not handed over after a restart of the computer. If only the broker stops, nothing is in doubt.
#[test] fn an_unmet_limit_is_in_doubt_only_after_a_restart_of_the_computer() {
    let mut t = Timed::new(); let send = |t: &Timed, kind: &str, field: &str| { let mut p = json!({"kind": kind, "to": ["b"], "parts": [{"type": "text", "text": field}]}); p[field] = json!(300); t.call("a", "message.send", p)["id"].as_str().unwrap().to_string() };
    let (task, start, ask, free) = (send(&t, "task", "deliver_within_s"), send(&t, "task", "start_within_s"), send(&t, "ask", "deliver_within_s"), t.send("task", "x", None)); let now = |t: &Timed, id: &str| { let v = t.w.status(); let r = v["requests"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone(); (r["state"].as_str().unwrap().to_string(), r["why"].as_str().map(String::from)) };
    t.without_broker(100, 0); for q in [&task, &start, &ask, &free] { assert_eq!(now(&t, q), ("open".into(), None)); }
    t.restart(1); let doubt = Some("time_unknown".to_string()); assert_eq!(now(&t, &task), ("uncertain".into(), doubt.clone())); assert_eq!(now(&t, &start), ("uncertain".into(), doubt.clone())); assert_eq!(now(&t, &ask), ("expired".into(), doubt)); assert_eq!(now(&t, &free), ("open".into(), None));
}
/// How long a call waits does not depend on the time of day.
#[test] fn waiting_ends_by_the_time_that_has_passed() {
    let mut t = Timed::new(); let f = t.w.file("wait"); std::fs::write(&f, json!({"v": "em/0.3", "id": 1, "method": "delivery.wait", "params": {"seconds": 30}}).to_string() + "\n").unwrap(); let out = t.w.file("waited");
    // Started by the agent's own shell, so the broker knows who asks. `sleep` keeps the connection open: who hangs up is not waited for.
    std::fs::write(t.w.file("b.do"), format!("(cat {}; sleep 40) | {NC} {}/broker.sock > {} 2>&1 &\n", f.display(), t.w.home(), out.display())).unwrap(); let said = || std::fs::read_to_string(&out).unwrap_or_default();
    for _ in 0..3 { t.jump(86400); std::thread::sleep(Duration::from_millis(700)); assert_eq!(said(), "", "a day later on the wall, but no time has passed"); }
    assert!((0..10).any(|_| { t.pass(31); t.jump(-31); until(3, || !said().is_empty()) }));
    let r: Value = serde_json::from_str(&said()).unwrap(); assert_eq!(r["result"], json!({"pending": null}), "{r}");
}
/// The computer's clock is set back an hour. Everything still lasts as long as it says, to the second.
#[test] fn a_clock_that_goes_back_does_not_lengthen_a_request() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(60)); t.jump(-3600); t.pass(59); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
#[test] fn a_clock_that_goes_back_does_not_hold_an_unconfirmed_message() {
    let mut t = Timed::new(); t.send("inform", "hello", None); assert!(!t.take().is_null()); t.jump(-3600); t.pass(4); assert!(t.take().is_null()); t.pass(1); assert!(t.take()["items"][0]["text"].as_str().unwrap().contains("hello"));
}
#[test] fn a_clock_that_goes_back_does_not_silence_a_sender() {
    let mut t = Timed::new(); for _ in 0..20 { t.send("inform", "x", None); } t.jump(-3600);
    let more = |t: &Timed| t.reply("a", "message.send", json!({"kind": "inform", "to": ["b"], "parts": [{"type": "text", "text": "x"}]}))["error"]["data"]["name"].clone(); t.pass(59); assert_eq!(more(&t), "rate_limited"); t.pass(1); assert_eq!(more(&t), Value::Null);
}
/// The broker cannot know how long it was off. It counts on from the latest moment that it stored, and from there exactly.
#[test] fn a_clock_that_went_back_while_the_broker_was_off() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(60)); t.send("inform", "hello", None); assert!(!t.take().is_null()); t.restart(-3600); assert_eq!(t.state(&q), "open");
    t.pass(5); assert!(t.take()["items"].as_array().unwrap().iter().any(|i| i["text"].as_str().unwrap().contains("hello"))); t.pass(54); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// Back, and then right again: the hour is not counted twice, nor lost when the computer sleeps after it.
#[test] fn back_and_forth_counts_once() {
    let mut t = Timed::new(); let (short, long) = (t.send("ask", "x", Some(60)), t.send("ask", "y", Some(600))); t.jump(-3600); t.pass(30); t.jump(3600); t.pass(29); assert_eq!(t.state(&short), "open"); t.pass(1); assert_eq!(t.state(&short), "expired");
    t.sleep(539); t.pass(1); assert_eq!(t.state(&long), "expired");
}
/// Sleep counts also while the time of day is behind and says nothing about it.
#[test] fn sleep_counts_after_the_clock_went_back() {
    let mut t = Timed::new(); let (short, long) = (t.send("ask", "x", Some(60)), t.send("ask", "y", Some(242))); t.jump(-3600); t.sleep(120); t.pass(1); assert_eq!(t.state(&short), "expired"); t.jump(-3600); t.sleep(119); t.pass(1); assert_eq!(t.state(&long), "open"); t.pass(1); assert_eq!(t.state(&long), "expired");
}
/// The clock was an hour behind and is set right while no broker runs, in whole or in part. The hour is not counted again.
#[test] fn a_clock_corrected_while_the_broker_is_off_adds_nothing() {
    for part in [3600, 1800, 3599] { let mut t = Timed::new(); let q = t.send("ask", "x", Some(60)); t.jump(-3600); t.pass(5); t.without_broker(5, part); assert_eq!(t.state(&q), "open"); t.pass(49); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired"); }
}
/// One second matters for a lease of five.
#[test] fn a_clock_set_back_by_a_second_costs_nothing_across_a_start() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(60)); t.send("inform", "hello", None); assert!(!t.take().is_null()); t.jump(-1); t.without_broker(4, 0); assert!(t.take().is_null()); t.pass(1); assert!(!t.take().is_null());
    t.jump(-1); t.without_broker(10, -1); t.pass(44); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// Starts of the broker give no new life, although the time of day is an hour behind.
#[test] fn starts_after_the_clock_went_back_give_no_new_life() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(100)); t.jump(-3600); t.pass(10); for _ in 0..3 { t.pass(10); t.without_broker(10, 0); t.sleep(5); } t.pass(14); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// How long the computer was off cannot be known while its clock is behind. What passed before is not given again.
#[test] fn a_restart_of_the_computer_after_the_clock_went_back_keeps_what_was_counted() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(100)); t.jump(-3600); t.pass(70); t.restart(10); assert_eq!(t.state(&q), "open"); t.pass(29); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// Setting the clock is not time that passes, forward as little as back.
#[test] fn a_clock_set_forward_ends_nothing_early() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(60)); t.send("inform", "hello", None); assert!(!t.take().is_null()); t.pass(1); t.jump(3600); t.pass(3); assert!(t.take().is_null()); t.pass(1); assert!(!t.take().is_null());
    t.pass(54); assert_eq!(t.state(&q), "open"); t.without_broker(0, 3600); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// The clock is behind and cannot say how long the computer was off. How long it has been on is certain.
#[test] fn time_since_the_restart_counts_before_the_broker_runs() {
    let mut t = Timed::new(); let (short, long) = (t.send("ask", "x", Some(120)), t.send("ask", "y", Some(180))); t.jump(-3600); t.pass(1); t.restart_late(10, 120); assert_eq!(t.state(&short), "expired"); assert_eq!(t.state(&long), "open"); t.pass(58); assert_eq!(t.state(&long), "open"); t.pass(1); assert_eq!(t.state(&long), "expired");
}
/// What has passed since the restart is certain, also with a right clock; the time off is not (em/0.3, T4).
#[test] fn time_since_the_restart_is_not_counted_twice() {
    let mut t = Timed::new(); let q = t.send("ask", "x", Some(200)); t.restart_late(10, 120); assert_eq!(t.state(&q), "open"); t.pass(80); /* one second passed after the last checkpoint and before the restart: it is not certain */ assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// People read the time of day, also after it was set, and the order stays.
#[test] fn what_people_read_shows_the_time_of_day() {
    let mut t = Timed::new(); let mut days = vec![]; let mut ids = vec![]; for set in [0, 7200, -3600, -86400] { t.jump(set); ids.push(t.send("ask", &format!("{set}"), None)); days.push(t.wall); }
    let all = t.w.status(); for (id, day) in ids.iter().zip(&days) { assert_eq!(all["requests"].as_array().unwrap().iter().find(|r| r["id"] == id.as_str()).unwrap()["history"][0]["at"], *day); }
    // Only the person may read conversations, and this test is no agent.
    let text = { use std::io::{BufRead, BufReader, Write}; let mut c = std::os::unix::net::UnixStream::connect(t.w.file("h/broker.sock")).unwrap(); writeln!(c, "{}", json!({"v": "em/0.3", "id": 1, "method": "messages.list", "params": {}})).unwrap(); let mut l = String::new(); BufReader::new(c).read_line(&mut l).unwrap(); serde_json::from_str::<Value>(&l).unwrap()["result"].clone() }; let shown: Vec<_> = text["messages"].as_array().unwrap().iter().filter_map(|m| Some((m["id"].as_str()?.to_string(), m["created_at"].as_str()?.to_string()))).filter(|m| ids.contains(&m.0)).collect();
    let day = |t: i64| { let o = std::process::Command::new("date").arg("-u").args(if cfg!(target_os = "linux") { vec!["-d".into(), format!("@{t}")] } else { vec!["-r".into(), t.to_string()] }).arg("+%Y-%m-%dT%H:%M:%SZ").output().unwrap(); String::from_utf8(o.stdout).unwrap().trim().to_string() }; assert_eq!(shown.len(), 4, "{text}"); for (id, at) in &shown { assert_eq!(*at, day(days[ids.iter().position(|x| x == id).unwrap()])); }
}
/// The program that reads for the agent counts the same way: what it keeps is still its own, whatever the clock says.
#[test] fn what_is_kept_stays_readable_when_the_clock_is_set() {
    for set in [3600, -3600] { let mut t = Timed::new(); t.send("ask", &"1😀".repeat(4000), None); assert!(t.w.hook("b", "tool").contains("`inbox`")); t.jump(set); let got = t.w.tool("b", "inbox", json!({})); assert!(got.contains("1😀1😀"), "{set}: {got}"); }
}
/// The system does not say which start this is. The hours that it has been on are no time that passed since the broker stopped.
#[test] fn a_start_without_a_name_is_no_restart_of_the_computer() {
    let mut t = Timed::new(); t.without_broker(1, 0); t.boot = 0; t.write(); t.without_broker(1, 0); let q = t.send("ask", "x", Some(60)); t.send("inform", "hello", None); assert!(!t.take().is_null());
    t.without_broker(1, 3600); assert!(t.take().is_null()); assert_eq!(t.state(&q), "open"); t.pass(4); assert!(!t.take().is_null()); t.pass(54); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired");
}
/// Nor may the client think that all it keeps is old: then nobody could read a long message to its end.
#[test] fn a_long_message_is_read_to_its_end_without_a_name_for_the_start() {
    let mut t = Timed::new(); t.boot = 0; t.write(); t.send("ask", &format!("{}END", "\u{1}😀".repeat(3998)), None); assert!(t.w.hook("b", "tool").contains("`inbox`"));
    let (one, two) = (t.w.tool("b", "inbox", json!({})), t.w.tool("b", "inbox", json!({}))); assert!(one.starts_with("Part 1 of 2") && !one.contains("END"), "{one}"); assert!(two.contains("END"), "{two}");
}
/// The broker stopped 15 minutes before the computer, which was off for 10 seconds and has run for 120. Only
/// these 120 are certain, whatever the clock shows, and what had passed when the broker last stored it: 2 seconds before, or just then, because the clock was set (em/0.3, T4).
#[test] fn what_a_restart_of_the_computer_can_hide() {
    for (set, counted) in [(0, 118), (-3600, 120)] { let mut t = Timed::new(); t.jump(set); t.pass(1); let q = t.send("ask", "x", Some(1200)); t.restart_late(910, 120); t.pass(1200 - counted - 1); assert_eq!(t.state(&q), "open"); t.pass(1); assert_eq!(t.state(&q), "expired"); }
}
/// em/0.3, D2 and D3: a text of several messages, too long for the host. Each has its own time and is confirmed by itself.
#[test] fn a_late_message_is_left_out_of_a_long_text_and_the_rest_is_read() {
    for (wait, late) in [(3, false), (20, true)] {
        let mut t = Timed::new(); t.send("inform", &"😀".repeat(6000), None); t.call("a", "message.send", json!({"kind": "inform", "to": ["b"], "parts": [{"type": "text", "text": "2😀".repeat(1000)}], "deliver_within_s": 10}));
        assert!(t.w.hook("b", "tool").contains("`inbox`")); let state = |t: &Timed| { let c = rusqlite::Connection::open(t.w.file("h/em.db")).unwrap(); let mut s = c.prepare("SELECT state FROM deliveries WHERE recipient='b' ORDER BY message_seq").unwrap(); s.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>() };
        let mut n = 0; let mut got = String::new(); let inbox = |t: &Timed| t.w.tool("b", "inbox", json!({}));
        // The first message alone takes more than one part.
        got += &inbox(&t); assert!(got.starts_with("Part 1 of") && got.contains("😀😀") && !got.contains("2😀2"), "{got}"); assert_eq!(state(&t), ["claimed", "claimed"]);
        t.pass(wait); while n < 5 { let x = inbox(&t); n += 1; if x.contains("Nothing is waiting") { break; } got += &x; }
        assert!(n < 5); assert_eq!(got.contains("2😀2"), !late, "{got}"); assert_eq!(state(&t), ["injected", if late { "expired" } else { "injected" }]);
        if late { let told = t.w.tool("a", "inbox", json!({})); assert!(told.contains("may have seen it"), "{told}"); }
    }
}
/// em/0.3 through the tools that an agent has: the limits, and the permission with its time.
#[test] fn an_agent_sets_the_limits_and_asks_before_it_begins() {
    let mut t = Timed::new(); let id = |s: String| s[s.find("msg_").unwrap()..].split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap().to_string();
    let task = |t: &Timed, text: &str| id(t.w.tool("a", "task", json!({"to": "b", "text": text, "deliver_within_s": 60, "start_within_s": 300, "expires_in_s": 1800}))); let answer = |t: &Timed, q: &str, outcome: &str| t.w.tool("b", "answer", json!({"id": q, "text": "x", "outcome": outcome}));
    let one = task(&t, "deploy 41"); let two = task(&t, "deploy 42"); let got = t.w.tool("b", "inbox", json!({})); assert!(got.contains("deploy 41") && got.contains("If it is an error, do not begin"), "{got}");
    t.pass(10); let a = t.w.tool("b", "answer", json!({"id": one, "outcome": "accepted"})); assert!(a.contains("290 seconds"), "without a text: {a}");
    let check = a.split('`').find(|x| x.contains(" in-time ")).unwrap().to_string(); let deploy = |t: &Timed| t.w.run("b", &format!("{check}echo DEPLOYED 2>&1")); assert_eq!(t.state(&one), "accepted");
    // Another task gets its permission now and is held up until the time is over.
    let held = task(&t, "deploy 40"); t.w.tool("b", "inbox", json!({})); let h = t.w.tool("b", "answer", json!({"id": held, "outcome": "accepted"})); let held = h.split('`').find(|x| x.contains(" in-time ")).unwrap().to_string();
    t.pass(288); assert!(deploy(&t).contains("DEPLOYED"), "{check}"); assert!(!deploy(&t).contains("DEPLOYED"), "one start for each attempt"); t.pass(12); assert!(!t.w.run("b", &format!("{held}echo DEPLOYED")).contains("DEPLOYED"), "held up, so it does not run"); assert_eq!((t.state(&one), t.state(&two)), ("accepted".into(), "expired".into())); let a = answer(&t, &two, "accepted"); assert!(a.starts_with("Not granted: do not begin."), "{a}");
    // One program that asks twice has one permission; another program that asks for the same attempt has none.
    let three = task(&t, "deploy 43"); t.w.tool("b", "inbox", json!({})); let q = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "answer", "arguments": {"id": three, "outcome": "accepted"}}});
    let both = t.w.run("b", &format!("printf '%s\\n%s\\n' '{q}' '{q}' | {EM} --home {} mcp", t.w.home())); assert_eq!((both.matches("You may begin within").count(), both.matches(" in-time ").count()), (2, 2), "{both}");
    let other = t.w.tool("b", "answer", json!({"id": three, "outcome": "accepted"})); assert!(other.contains("already accepted") && !other.contains(" in-time "), "{other}");
    t.w.tool("a", "tell", json!({"to": "b", "text": "note-7", "deliver_within_s": 30})); t.pass(30); assert!(!t.w.tool("b", "inbox", json!({})).contains("note-7")); assert!(t.w.tool("a", "inbox", json!({})).contains("not delivered"));
}

#[test]
fn a_throttled_task_retries_only_while_the_host_still_wants_it() {
    let mut t = Timed::new();
    for i in 0..20 { t.send("inform", &format!("note {i}"), None); }
    let task = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"task","arguments":{"to":"b","text":"inspect"}}});
    let ping = json!({"jsonrpc":"2.0","id":2,"method":"ping"});
    let cancel = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}});
    let mcp = format!("{EM} --home {} mcp --page 24000", t.w.home());
    let cancelled = t.w.run("a", &format!("printf '%s\\n' '{task}' '{cancel}' '{ping}' | {mcp}"));
    assert_eq!(serde_json::from_str::<Value>(&cancelled).unwrap()["id"], 2);
    assert!(t.w.tool("a", "task", json!({"to":"b","text":"timed","expires_in_s":30})).contains("20 messages"));
    // EOF is a disconnect, even if the host can still read the refusal.
    let closed = t.w.run("a", &format!("echo '{task}' | {mcp}"));
    assert_eq!(serde_json::from_str::<Value>(&closed).unwrap()["result"]["isError"], true);
    // A ping answered before the task shows that the first send was refused.
    let out = t.w.file("responses");
    std::fs::write(t.w.file("a.do"), format!("(echo '{task}'; echo '{ping}'; sleep 6) | {mcp} > {}\n", out.display())).unwrap();
    let responses = || std::fs::read_to_string(&out).unwrap_or_default().lines()
        .filter_map(|s| serde_json::from_str::<Value>(s).ok()).collect::<Vec<_>>();
    assert!(until(5, || !responses().is_empty()));
    assert_eq!(responses()[0]["id"], 2);
    t.pass(60);
    assert!(until(5, || responses().len() == 2));
    let answer = &responses()[1];
    assert_eq!(answer["id"], 1);
    assert_ne!(answer["result"]["isError"], true, "{answer}");
    let status = t.w.status();
    let tasks = status["requests"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert!(answer["result"]["content"][0]["text"].as_str().unwrap().starts_with(tasks[0]["id"].as_str().unwrap()));
}

#[test]
fn queued_tasks_survive_throttling_and_cancel_individually() {
    let mut t = Timed::new();
    for i in 0..20 { t.send("inform", &format!("note {i}"), None); }
    let task = |id| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"task","arguments":{"to":"b","text":format!("inspect {id}")}}});
    let cancel = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}});
    let agents = json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"agents","arguments":{}}});
    let out = t.w.file("responses");
    let input = [task(1),task(2),task(3),cancel,agents].map(|r| format!("echo '{r}'")).join("; ");
    std::fs::write(t.w.file("a.do"), format!("({input}; sleep 6) | {EM} --home {} mcp --page 24000 > {}\n", t.w.home(), out.display())).unwrap();
    let responses = || std::fs::read_to_string(&out).unwrap_or_default().lines()
        .filter_map(|s| serde_json::from_str::<Value>(s).ok()).collect::<Vec<_>>();
    assert!(until(5, || responses().iter().any(|r| r["id"] == 4)));
    assert_eq!(responses().len(), 1, "only the unrelated call should finish");
    t.pass(60);
    assert!(until(5, || responses().len() == 3));
    let replies = responses();
    assert!(replies.iter().all(|r| r["result"]["isError"] != true));
    let status = t.w.status();
    let tasks = status["requests"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    for id in [1,3] {
        let reply = replies.iter().find(|r| r["id"] == id).unwrap();
        assert!(tasks.iter().any(|r| r["parts"][0]["text"] == format!("inspect {id}") &&
            reply["result"]["content"][0]["text"].as_str().unwrap().starts_with(r["id"].as_str().unwrap())));
    }
}

#[test]
fn pairing_expires_but_a_live_grant_outlasts_idle_connections() {
    use pairing::{Link, approve, scope};
    let mut t = Timed::empty();
    t.w.status();
    let mut s = Link::new(&t.w);
    let p = scope(&t.w);
    let pending = s.ok("client.open", p.clone());
    t.pass(45);
    assert_eq!(s.ok("client.open", p.clone())["expires_in_s"], 15);
    t.pass(15);
    assert_ne!(s.ok("client.open", p.clone())["request"], pending["request"]);
    approve(&t.w, &mut s, &p);
    s.disconnect();
    t.pass(65);
    let mut s = Link::new(&t.w);
    assert_eq!(s.ok("client.open", p)["state"], "open");
    s.ok("client.close", json!({}));
    drop(s);
    t.pass(1);
    // The next tick exits, so there will be no settled signal.
    t.passed += 64;
    t.awake += 64;
    t.wall += 64;
    t.write();
    assert!(until(10, || !t.w.file("h/broker.sock").exists()));
    // Revoking the offline route starts a fresh broker on the same test clock.
    pairing::operator(&t.w, &["revoke", "sona", t.w.file("proj").to_str().unwrap()]);
    t.pass(1);
}

#[test]
fn a_client_can_follow_up_on_a_broker_notice_for_an_undelivered_note() {
    use pairing::{Link, approve, scope};
    let mut t = Timed::new();
    let mut s = Link::new(&t.w);
    approve(&t.w, &mut s, &scope(&t.w));
    let note = s.ok(
        "message.send",
        json!({
            "id":em_protocol::new_id("msg_"), "kind":"inform", "to":["b"],
            "parts":[{"type":"text","text":"A short-lived note"}], "deliver_within_s":1
        }),
    );
    t.pass(2);
    let db = rusqlite::Connection::open(t.w.file("h/em.db")).unwrap();
    let notice: String = db
        .query_row(
            "SELECT id FROM messages WHERE sender='broker' AND reply_to=?",
            [note["id"].as_str().unwrap()],
            |row| row.get(0),
        )
        .unwrap();
    s.ok(
        "message.send",
        json!({
            "id":em_protocol::new_id("msg_"),"kind":"ask","to":["b"],"reply_to":notice,
            "parts":[{"type":"text","text":"Did the build start?"}]
        }),
    );
}
