//! What an adapter took from the broker, message by message: each has its own time and is confirmed by itself.
use crate::Client;
use serde_json::{Value, json};
use std::time::Duration;

pub struct Item {
    pub text: String,
    /// What confirms or releases it. None for a reminder of something that was delivered before.
    pub receipt: Option<Value>,
    /// How long after the taking the adapter may still begin to show it. None: at any time.
    pub left: Option<Duration>,
}
/// At least one item. `at`: how much time had passed in this start of the computer when they were asked for.
pub struct Taken { pub at: Duration, pub items: Vec<Item> }
impl Taken {
    pub fn text(&self) -> String { self.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n\n") }
    pub fn receipt(&self) -> Value { self.items.iter().filter_map(|i| i.receipt.clone()).collect() }
}
impl Client {
    /// Takes what waits, to be shown at once: messages, and what the person has to say.
    pub fn take(&self, point: &str, limit: Duration) -> anyhow::Result<Option<Taken>> {
        let taken = self.take_messages(point, limit)?; if !self.brief_is_there(point) { return Ok(taken); }
        // Without a message the broker believes that the agent rests now, or it is blocked, and then gets nothing.
        let alone = taken.is_none() && point != "working"; if alone && !self.rests(limit) { return Ok(None); }
        let own = self.brief_waits(point); if own.is_empty() { return Ok(taken); }
        // Once more: another hook may have held us up. Then it is given again when the time of this taking is over.
        if alone { if !self.rests(limit) { return Ok(None); } let _ = self.call_in("session.state", json!({"state": "working"}), limit); }
        let mut t = taken.unwrap_or(Taken { at: em_clock::elapsed(), items: vec![] }); t.items.splice(0..0, own); Ok(Some(t))
    }
    /// A message whose time is over is given back unshown and left out.
    fn take_messages(&self, point: &str, limit: Duration) -> anyhow::Result<Option<Taken>> {
        loop {
            // Counted from before the question, so the broker's own time is never shorter.
            let at = em_clock::elapsed(); let r = self.call_in("delivery.take", json!({"point": point}), limit)?;
            let Some(l) = r["items"].as_array().filter(|l| !l.is_empty()) else { return Ok(None) };
            let items = l.iter().map(|i| Item { text: i["text"].as_str().unwrap_or("").into(), receipt: Some(i["receipt"].clone()).filter(|r| !r.is_null()), left: i["left_ms"].as_u64().map(Duration::from_millis) });
            let passed = em_clock::elapsed().saturating_sub(at); let (late, items): (Vec<_>, Vec<_>) = items.partition(|i| i.left.is_some_and(|l| passed >= l));
            self.release(&late.into_iter().filter_map(|i| i.receipt).collect(), limit);
            if !items.is_empty() { return Ok(Some(Taken { at, items })); }
            // Nothing is shown, so the broker has to know that the agent rests: ask again. What was given back waits for a while.
        }
    }
    /// These were shown whole.
    pub fn confirm(&self, receipt: &Value, limit: Duration) -> anyhow::Result<()> {
        let receipt = &self.brief_shown(receipt);
        if receipt.as_array().is_some_and(|r| r.is_empty()) { return Ok(()); }
        self.call_in("delivery.confirm", json!({"receipt": receipt}), limit).map(drop)
    }
    /// These were not shown at all. If this gets lost, the claim runs out.
    pub(crate) fn release(&self, receipt: &Value, limit: Duration) {
        let receipt: Value = receipt.as_array().into_iter().flatten().filter(|r| !r.is_object()).cloned().collect();
        if receipt.as_array().is_some_and(|r| !r.is_empty()) { let _ = self.call_in("delivery.release", json!({"receipt": receipt}), limit); }
    }
}

/// For a shell. Paths with quotes are refused before they come here.
pub fn word(w: &str) -> String { if w.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b)) { w.into() } else { format!("'{w}'") } }
/// The name of the command that only says whether there is still time. A host may allow it without asking, so it takes nothing but that time.
pub const IN_TIME: &str = "in-time";
/// How much time has passed in this start of the computer: what `check` counts from. Ask before the permission is asked for.
pub fn passed() -> Duration { em_clock::elapsed() }
/// What an agent puts in front of a shell command, so that it does not run late if it was held up after the permission, for
/// example at a prompt. `left`: the time of the permission.
/// It names the end twice, in time that has passed and in time of day, the start of the computer, and which work it is for.
pub fn check(program: &str, asked: Duration, left: Duration, work: &str) -> String {
    let b = em_clock::boot(); let day = (em_clock::wall() + left).saturating_sub(em_clock::elapsed().saturating_sub(asked));
    format!("{} {IN_TIME} {} {} {} {work}", word(program), (asked + left).as_secs(), day.as_secs(), if b.is_empty() { "-" } else { &b })
}
/// What that command says: go, or why not.
#[derive(Debug, PartialEq)]
pub enum May { Begin, TooLate, Begun }
/// Runs it. The first one in time is the start of this work, and there is no second (em/0.3, S5). A sandbox may forbid the record;
/// then only the time counts, and the agent was told to begin only if nothing was begun.
pub fn begin(args: &[String], records: &std::path::Path) -> May {
    let [time @ .., work] = args else { return May::TooLate }; if work.is_empty() || !work.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') { return May::TooLate; }
    // First: who began in time must not be told later that nothing was begun.
    if records.join(work).exists() { return May::Begun; } if !in_time(time) { return May::TooLate; }
    let _ = crate::private_dir(records);
    match std::fs::OpenOptions::new().write(true).create_new(true).open(records.join(work)) { Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => May::Begun, _ => May::Begin }
}
/// Where starts are recorded: a place that the sandboxes of the hosts let a command write to.
pub fn records() -> std::path::PathBuf { std::env::temp_dir().join("em-started") }
/// True while there is time. After a restart of the computer nobody knows, so there is none.
fn in_time(args: &[String]) -> bool {
    let [until, day, boot] = args else { return false }; let (Ok(until), Ok(day)) = (until.parse(), day.parse()) else { return false };
    is_left(until, day, boot, em_clock::elapsed().as_secs(), em_clock::wall().as_secs(), &em_clock::boot())
}
/// The sandbox of a host may hide which start of the computer it is. Then both times must say that as much
/// is left: after a restart they differ, as they do if the time of day was changed. In doubt there is no time.
fn is_left(until: u64, day: u64, boot: &str, elapsed: u64, wall: u64, now: &str) -> bool {
    let known = boot != "-" && !now.is_empty(); let (Some(a), Some(b)) = (until.checked_sub(elapsed).filter(|n| *n > 0), if known { Some(0) } else { day.checked_sub(wall).filter(|n| *n > 0) }) else { return false };
    if known { boot == now } else { a.abs_diff(b) <= 3 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{BufRead, BufReader, Write}, os::unix::net::UnixListener};
    /// Plays a broker that gives these answers, one after the other, and returns what it was asked.
    fn play(answers: Vec<Value>, f: impl FnOnce(&Client)) -> Vec<Value> {
        let home = std::env::temp_dir().join(format!("em-taken-{}-{}", std::process::id(), answers.len())); std::fs::create_dir_all(&home).unwrap(); let _ = std::fs::remove_file(home.join("broker.sock"));
        let l = UnixListener::bind(home.join("broker.sock")).unwrap();
        let t = std::thread::spawn(move || answers.into_iter().map(|a| { let (mut c, _) = l.accept().unwrap(); let mut q = String::new(); BufReader::new(c.try_clone().unwrap()).read_line(&mut q).unwrap(); writeln!(c, "{}", json!({"id": 1, "result": a})).unwrap(); let q: Value = serde_json::from_str(&q).unwrap(); json!([q["method"], q["params"]["receipt"]]) }).collect());
        f(&Client { home: home.clone(), broker: vec![] }); let asked = t.join().unwrap(); std::fs::remove_dir_all(home).unwrap(); asked
    }
    fn item(n: i64, left: Option<u64>) -> Value { json!({"text": format!("m{n}"), "receipt": [n, 1], "left_ms": left}) }
    #[test] fn a_late_message_is_given_back_and_holds_up_no_other() {
        let asked = play(vec![json!({"items": [item(1, Some(60_000)), item(2, Some(0)), item(3, None), {"text": "owed", "receipt": null, "left_ms": null}]}), Value::Null], |c| {
            let t = c.take("idle", Duration::from_secs(5)).unwrap().unwrap(); assert_eq!((t.text().as_str(), t.receipt()), ("m1\n\nm3\n\nowed", json!([[1, 1], [3, 1]])));
        });
        assert_eq!(asked, [json!(["delivery.take", null]), json!(["delivery.release", [[2, 1]]])]);
    }
    #[test] fn the_check_says_yes_only_before_its_time() {
        let now = em_clock::elapsed(); let args = |c: String| c.split(' ').skip(2).take(3).map(String::from).collect::<Vec<_>>();
        assert!(in_time(&args(check("/x/em", now, Duration::from_secs(60), "w")))); assert!(!in_time(&args(check("/x/em", now, Duration::ZERO, "w")))); assert!(!in_time(&args(check("/x/em", now.saturating_sub(Duration::from_secs(90)), Duration::from_secs(60), "w"))));
        let mut other = args(check("/x/em", now, Duration::from_secs(60), "w")); other[2] = "another-start".into(); assert!(!in_time(&other)); assert!(!in_time(&[])); assert!(!in_time(&["x".into(), "1".into(), "-".into()]));
        assert!(check("/a b/em", now, Duration::from_secs(9), "w").starts_with("'/a b/em' in-time "));
    }
    /// em/0.3, S5: also if many ask in the same moment.
    #[test] fn one_attempt_has_one_start() {
        let d = std::env::temp_dir().join(em_protocol::new_id("em-begin-")); let now = em_clock::elapsed(); let args = |left, work| check("/x/em", now, Duration::from_secs(left), work).split(' ').skip(2).map(String::from).collect::<Vec<_>>();
        assert_eq!(begin(&args(0, "msg_1-1"), &d), May::TooLate); // and this is no start
        let a = args(60, "msg_1-1"); let got: Vec<_> = std::thread::scope(|s| (0..8).map(|_| s.spawn(|| begin(&a, &d))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect());
        assert_eq!((got.iter().filter(|m| **m == May::Begin).count(), got.iter().filter(|m| **m == May::Begun).count()), (1, 7));
        assert_eq!(begin(&args(0, "msg_1-1"), &d), May::Begun, "also when the time is over"); assert_eq!(begin(&args(60, "msg_1-2"), &d), May::Begin); assert_eq!(begin(&args(60, "../x"), &d), May::TooLate); assert_eq!(begin(&[], &d), May::TooLate);
        // Where nothing can be recorded, only the time counts.
        assert_eq!(begin(&a, std::path::Path::new("/dev/null/x")), May::Begin); std::fs::remove_dir_all(d).unwrap();
    }
    /// Until 1000 after the start, which is 501000 by the time of day.
    #[test] fn without_the_name_of_the_start_both_times_must_agree() {
        let left = |boot, elapsed, wall, now| is_left(1000, 501_000, boot, elapsed, wall, now);
        for (boot, now) in [("a", ""), ("-", "a"), ("-", "")] {
            assert!(left(boot, 900, 500_900, now) && left(boot, 999, 500_999, now)); assert!(!left(boot, 1000, 501_000, now) && !left(boot, 2000, 502_000, now));
            assert!(!left(boot, 20, 500_950, now), "restarted"); assert!(!left(boot, 20, 501_100, now), "restarted, and late");
            assert!(!left(boot, 900, 500_000, now), "the time of day went back"); assert!(!left(boot, 1100, 500_900, now), "it was set back to hide the delay"); assert!(!left(boot, 900, 600_000, now));
        }
        assert!(left("a", 999, 0, "a") && left("a", 999, 900_000, "a"), "with the name the time of day does not matter"); assert!(!left("a", 1000, 0, "a") && !left("a", 20, 500_020, "b"));
    }
    /// The broker thinks that the agent works on what it was given. Only a question that finds nothing says that it rests.
    #[test] fn if_all_are_late_it_asks_again() {
        let asked = play(vec![json!({"items": [item(1, Some(0))]}), Value::Null, Value::Null], |c| assert!(c.take("turn_end", Duration::from_secs(5)).unwrap().is_none()));
        assert_eq!(asked.iter().map(|a| a[0].as_str().unwrap()).collect::<Vec<_>>(), ["delivery.take", "delivery.release", "delivery.take"]);
    }
}
