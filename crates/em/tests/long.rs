//! Messages longer than a host takes at once. The host's side is played as its documentation describes it; no model is used.
mod world;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use world::*;

/// Above this, Claude Code shows the model a preview only. Counted as its language counts: an emoji is two.
const HOST: usize = 10_000;
fn units(s: &str) -> usize { s.encode_utf16().count() }
/// What a hook put into the session.
fn put(out: &str) -> Option<String> { let v: Value = serde_json::from_str(out).ok()?; v["reason"].as_str().or(v["hookSpecificOutput"]["additionalContext"].as_str()).map(String::from) }
fn inbox(w: &World, who: &str) -> String { w.tool(who, "inbox", json!({})) }
/// State and attempts of each delivery to `who`, oldest first.
fn deliveries(w: &World, who: &str) -> Vec<(String, i64)> {
    let c = rusqlite::Connection::open_with_flags(w.file("h/em.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap(); let mut s = c.prepare("SELECT state,attempts FROM deliveries WHERE recipient=? ORDER BY message_seq").unwrap();
    s.query_map([who], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}
fn injected(n: i64) -> (String, i64) { ("injected".into(), n) }
/// Reads until nothing is left to continue; returns the text put together again and how many calls it took.
fn read_all(w: &World, who: &str) -> (String, usize) {
    let (mut all, mut n) = (String::new(), 0); let new = deliveries(w, who).iter().any(|d| d.0 != "injected");
    loop { let t = inbox(w, who); n += 1; assert!(n < 40); assert!(serde_json::to_string(&t).unwrap().len() <= 25_000, "a tool result the host would not show whole");
        if !t.starts_with("Part ") { return (all + &t, n); } let (head, body) = t.split_once("\n\n").unwrap(); all += body; let mut x = head.split(' ').filter_map(|x| x.trim_end_matches(['.', ',']).parse::<usize>().ok()); if x.next() == x.next() { return (all, n); }
        assert!(!new || deliveries(w, who).iter().any(|d| d.0 == "claimed"), "a part is not the whole, so nothing is delivered yet");
    }
}
fn pair() -> World { let mut w = World::new(); w.start("a", &[]); w.start("b", &["--tasks-from", "a"]); w.hook("b", "prompt"); w }
fn tell(w: &World, text: &str) -> String { let f = w.file("say"); std::fs::write(&f, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "tell", "arguments": {"to": "b", "text": text}}}).to_string() + "\n").unwrap(); let r = w.run("a", &format!("{EM} --home {} mcp < {}", w.home(), f.display())); assert!(r.contains("msg_"), "{r}"); r }
fn ask(w: &World, from: &str, to: &str, text: &str, about: Option<&str>) -> String { id(&w.tool(from, "ask", json!({"to": to, "text": text, "about": about}))) }

#[test] fn text_below_at_and_above_the_limit_of_the_host() {
    let w = pair(); tell(&w, "x"); let around = units(&put(&w.hook("b", "tool")).unwrap()) - 1;
    for (n, (size, whole)) in [(HOST - 1, true), (HOST, false), (HOST + 1, false)].into_iter().enumerate() {
        // At most 8,000 characters fit into a message, so some of them count twice.
        let need = size - around; let twice = need - 7000; let text = "😀".repeat(twice) + &"y".repeat(need - 2 * twice);
        tell(&w, &text); let t = put(&w.hook("b", "tool")).unwrap(); assert!(units(&t) < HOST); assert_eq!(t.contains(&text), whole, "{size}");
        if !whole { assert!(t.contains("`inbox`") && !t.contains("y"), "a signal without the peer's words: {t}"); assert_eq!(deliveries(&w, "b")[n + 1], ("claimed".into(), 1), "not delivered yet"); let (got, _) = read_all(&w, "b"); assert!(got.contains(&text)); assert_eq!(units(&got), size); }
        assert_eq!(deliveries(&w, "b")[n + 1], injected(1));
    }
}
#[test] fn an_answer_that_brings_its_long_question_along_arrives_whole() {
    let w = pair(); let (question, answer) = ("q".repeat(8000), "r".repeat(8000)); let q = ask(&w, "a", "b", &question, None); w.hook("b", "tool");
    let back = ask(&w, "b", "a", "Which one?", Some(&q)); w.hook("a", "stop"); w.tool("a", "answer", json!({"id": back, "text": answer}));
    let t = put(&w.hook("b", "stop")).unwrap(); assert!(units(&t) < HOST && t.contains("`inbox`"), "{}", units(&t)); assert_eq!(deliveries(&w, "b")[1], ("claimed".into(), 1));
    let (got, _) = read_all(&w, "b"); assert!(got.contains(&question) && got.contains(&answer)); assert_eq!(deliveries(&w, "b"), [injected(1), injected(1)]);
    assert!(w.tool("b", "answer", json!({"id": q, "text": "done"})).contains("Sent to a"));
}
/// The claim is still held by the hook when the agent asks. "Nothing is waiting" would be wrong then.
#[test] fn an_immediate_inbox_gives_what_the_hook_could_not() {
    let w = pair(); let text = "é😀".repeat(4000); tell(&w, &text); let t = Instant::now(); assert!(put(&w.hook("b", "tool")).unwrap().contains("`inbox`"));
    let got = read_all(&w, "b").0; assert!(t.elapsed() < Duration::from_secs(4), "within the claim"); assert!(got.contains(&text)); assert_eq!(deliveries(&w, "b"), [injected(1)]);
}
#[test] fn a_late_inbox_takes_it_again_and_shows_no_closed_request() {
    let w = pair(); let (one, two) = ("1😀".repeat(4000), "2😀".repeat(4000)); let q = ask(&w, "a", "b", &one, None); w.hook("b", "tool"); w.tool("a", "cancel", json!({"id": q, "text": "never mind"}));
    ask(&w, "a", "b", &two, None); std::thread::sleep(Duration::from_millis(5200));
    let (got, _) = read_all(&w, "b"); assert!(got.contains("never mind") && got.matches("1😀").count() < 200, "of a closed request only the excerpt in its notice"); assert!(got.contains(&two)); assert_eq!(deliveries(&w, "b").last().unwrap(), &injected(1));
    let w = pair(); tell(&w, &one); w.hook("b", "tool"); std::thread::sleep(Duration::from_millis(5200)); assert!(read_all(&w, "b").0.contains(&one)); assert_eq!(deliveries(&w, "b"), [injected(2)]);
}
/// Just before the claim ends is the hardest moment: neither the kept text nor a new take may be missed.
#[test] fn an_inbox_at_the_end_of_the_claim_misses_nothing() {
    for wait in [3800, 4300, 4900] { let w = pair(); let text = "z😀".repeat(4000); tell(&w, &text); w.hook("b", "tool"); std::thread::sleep(Duration::from_millis(wait)); assert!(read_all(&w, "b").0.contains(&text), "{wait} ms"); assert_eq!(deliveries(&w, "b")[0].0, "injected"); }
}
#[test] fn several_long_messages_all_arrive_in_order() {
    let w = pair(); let texts: Vec<String> = ["1😀", "2😀", "3😀"].iter().map(|s| s.repeat(4000)).collect(); for t in &texts { tell(&w, t); }
    for t in &texts { assert!(put(&w.hook("b", "tool")).unwrap().contains("`inbox`")); assert!(read_all(&w, "b").0.contains(t)); } assert_eq!(deliveries(&w, "b"), [injected(1), injected(1), injected(1)]); assert_eq!(w.hook("b", "tool"), "");
}
#[test] fn every_character_survives_the_parts() {
    let w = pair(); for s in ["\u{1}", "\"\\\n\t", "漢字", "👩‍👩‍👧", "e\u{301}\u{2028}", "</peer_message>&<x>"] {
        let n = 8000 / s.chars().count(); let text = s.repeat(n); tell(&w, &text); let direct = put(&w.hook("b", "tool")).unwrap(); assert!(units(&direct) < HOST); let got = if direct.contains("too long") { read_all(&w, "b").0 } else { direct };
        // The wrapper escapes markup; everything else is as it was sent.
        let shown = if s.contains('<') { got.matches("peer_message").count() } else { got.matches(s).count() }; assert!(shown >= n, "{s:?}: {shown} of {n}");
    }
    assert!(deliveries(&w, "b").iter().all(|d| *d == injected(1)), "{:?}", deliveries(&w, "b"));
}
#[test] fn an_agent_that_stops_in_the_middle_gets_it_all_again() {
    let mut w = pair(); let text = "\u{1}😀".repeat(4000); let q = ask(&w, "a", "b", &text, None); w.hook("b", "tool"); assert!(inbox(&w, "b").starts_with("Part 1 of ")); assert_eq!(deliveries(&w, "b"), [("claimed".into(), 1)]);
    unsafe { libc::kill(w.launcher("b"), libc::SIGKILL); } assert!(until(5, || w.agent("b") == "gone")); w.start("b", &["--resume"]);
    let (got, _) = read_all(&w, "b"); assert_eq!(got.matches('\u{1}').count(), 4000, "from its beginning, and once"); assert_eq!(deliveries(&w, "b"), [injected(2)]); assert_eq!(w.status()["requests"][0]["id"], q.as_str()); assert_eq!(w.status()["requests"].as_array().unwrap().len(), 1);
}
#[test] fn a_new_or_shortened_conversation_starts_with_the_first_part() {
    let w = pair(); let text = "\u{1}😀".repeat(4000); tell(&w, &text); w.hook("b", "tool"); assert!(inbox(&w, "b").starts_with("Part 1 of ")); w.run("b", &format!("echo '{{\"source\": \"compact\"}}' | {EM} --home {} hook claude start", w.home()));
    assert_eq!(read_all(&w, "b").0.matches('\u{1}').count(), 4000);
}
#[test] fn tools_used_in_between_cost_no_attempt_and_double_nothing() {
    let w = pair(); let text = "\u{1}😀".repeat(4000); let q = ask(&w, "a", "b", &text, None); assert!(put(&w.hook("b", "tool")).unwrap().contains("`inbox`"));
    for _ in 0..3 { std::thread::sleep(Duration::from_millis(1900)); for _ in 0..3 { assert_eq!(w.hook("b", "tool"), "", "said once is enough while it works"); } }
    // Longer than a claim lasts; the first part costs a second attempt, the others none.
    assert!(inbox(&w, "b").starts_with("Part 1 of ")); std::thread::sleep(Duration::from_millis(5200)); w.hook("b", "tool"); assert!(inbox(&w, "b").starts_with("Part 2 of ")); w.hook("b", "tool"); read_all(&w, "b"); assert_eq!(deliveries(&w, "b"), [injected(2)]);
    assert!(inbox(&w, "b").contains(&q), "still owed"); read_all(&w, "b"); assert_eq!(deliveries(&w, "b"), [injected(2)]); assert_eq!(w.status()["requests"].as_array().unwrap().len(), 1); assert_eq!(w.status()["requests"][0]["state"], "open");
}
/// It must neither be recorded as delivered nor keep the agent going for ever.
#[test] fn an_agent_that_never_reads_it_is_reminded_and_then_left_alone() {
    let w = pair(); tell(&w, &"n😀".repeat(4000)); assert!(put(&w.hook("b", "tool")).is_some()); assert!(put(&w.hook("b", "stop")).unwrap().contains("`inbox`"), "reminded at the end of its turn");
    let mut more = 0; while put(&w.hook("b", "stop")).is_some() { more += 1; assert!(more < 6); } assert_ne!(deliveries(&w, "b")[0].0, "injected"); assert!(until(2, || w.agent("b") == "idle"));
}

// ---- What is closed while it is kept. A closure that the broker has stored before a part is handed over keeps that part back.
/// Two marks, 8,000 characters at most; the excerpt in a notice shows some of them.
fn body(mark: char) -> String { format!("{mark}😀").repeat(4000) }
fn shows(t: &str, mark: char) -> bool { t.matches(mark).count() >= 200 }
/// The person, in a terminal of their own.
fn person(w: &World, what: &str, id: &str) { let o = in_terminal(&["--home", &w.home(), what, id]).stdin(std::process::Stdio::null()).output().unwrap(); assert!(String::from_utf8_lossy(&o.stdout).contains("Done"), "{o:?}"); }
fn state(w: &World, id: &str) -> String { w.status()["requests"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()["state"].as_str().unwrap().into() }
fn cancel(w: &World, id: &str) { assert!(w.tool("a", "cancel", json!({"id": id, "text": "never mind"})).contains("msg_")); }

#[test] fn cancelled_before_the_first_read_is_not_shown() {
    let w = pair(); let q = ask(&w, "a", "b", &body('1'), None); assert!(put(&w.hook("b", "tool")).unwrap().contains("`inbox`")); cancel(&w, &q); let t = Instant::now();
    let got = inbox(&w, "b"); assert!(t.elapsed() < Duration::from_secs(3), "nothing else to wait for"); assert!(!shows(&got, '1'), "{}", got.len()); assert!(got.contains("never mind"), "{got}"); assert_eq!(deliveries(&w, "b"), [("expired".into(), 1), injected(1)]); assert!(!inbox(&w, "b").contains("never mind"));
}
#[test] fn cancelled_between_parts_ends_the_reading() {
    for wait in [0, 5200] { let w = pair(); let q = ask(&w, "a", "b", &"\u{1}😀".repeat(4000), None); w.hook("b", "tool"); assert!(inbox(&w, "b").starts_with("Part 1 of 2")); cancel(&w, &q); std::thread::sleep(Duration::from_millis(wait));
        let got = inbox(&w, "b"); assert!(!shows(&got, '\u{1}')); assert!(got.contains("never mind") && got.contains("Do not act on"), "{got}"); assert_eq!(deliveries(&w, "b")[0], ("expired".into(), 1)); }
}
#[test] fn closed_by_the_person_while_kept_is_not_shown() {
    let w = pair(); let q = ask(&w, "a", "b", &body('1'), None); w.hook("b", "tool"); person(&w, "close", &q); let got = inbox(&w, "b"); assert!(!shows(&got, '1')); assert!(got.contains("The person closed this request"), "{got}");
}
#[test]
fn expired_while_kept_is_not_shown() {
    // The hook has to come before the end of the request. On a slow computer that takes a longer life.
    for life in [1, 3, 9] {
        let w = pair();
        let f = w.file("ask");
        std::fs::write(&f, json!({"v": "em/0.3", "id": 1, "method": "message.send", "params": {"kind": "ask", "to": ["b"], "expires_in_s": life, "parts": [{"type": "text", "text": body('1')}]}}).to_string() + "\n").unwrap();
        let r = w.run(
            "a",
            &format!("{NC} {}/broker.sock < {}", w.home(), f.display()),
        );
        assert!(r.contains("msg_"), "{r}");
        let Some(signal) = put(&w.hook("b", "tool")) else {
            assert_eq!(
                w.status()["requests"][0]["state"],
                "expired",
                "not given, so it was too late"
            );
            continue;
        };
        // A claim may expire before the hook can keep it. The next take then
        // returns the broker's notice instead. Check this outcome, then still
        // require a successful hold with a longer lifetime below.
        if signal.contains("no longer wanted") {
            assert!(signal.contains("from=\"broker\""));
            assert!(!shows(&signal, '1'));
            assert_eq!(w.status()["requests"][0]["state"], "expired");
            assert!(!shows(&inbox(&w, "b"), '1'));
            continue;
        }
        assert!(signal.contains("`inbox`"), "unexpected signal: {signal}");
        assert!(until(life + 3, || w.status()["requests"][0]["state"] == "expired"));
        let got = inbox(&w, "b");
        assert!(!shows(&got, '1'));
        assert!(
            got.contains("Do not act on") && got.contains("no longer wanted"),
            "{got}"
        );
        return;
    }
    panic!("the hook never came in time");
}
#[test] fn one_cancelled_request_does_not_hold_back_the_others() {
    let w = pair(); let half = |m: char| format!("{m}😀").repeat(1900); let q = ask(&w, "a", "b", &half('1'), None); tell(&w, &half('2')); assert!(put(&w.hook("b", "tool")).unwrap().contains("`inbox`")); assert_eq!(deliveries(&w, "b").iter().filter(|d| d.0 == "claimed").count(), 2, "one take gave both"); cancel(&w, &q);
    let (got, _) = read_all(&w, "b"); assert!(!shows(&got, '1')); assert!(got.contains(&half('2')) && got.contains("never mind")); assert_eq!(deliveries(&w, "b"), [("expired".into(), 1), injected(2), injected(1)]);
}
#[test] fn an_answer_arrives_without_the_question_that_was_cancelled_meanwhile() {
    let w = pair(); let q = ask(&w, "a", "b", &body('1'), None); w.hook("b", "tool"); read_all(&w, "b"); let back = ask(&w, "b", "a", "Which one?", Some(&q)); w.hook("a", "stop"); w.tool("a", "answer", json!({"id": back, "text": "r".repeat(3000)}));
    assert!(put(&w.hook("b", "stop")).unwrap().contains("`inbox`")); cancel(&w, &q); let (got, _) = read_all(&w, "b"); assert!(!shows(&got, '1')); assert!(got.contains(&"r".repeat(3000)) && got.contains("never mind"));
}
/// A new conversation: whether it was done is for the person to say. After a retry the old claim is void, and the text now carries a warning.
#[test] fn what_went_to_the_person_is_shown_only_after_they_retry_it() {
    let w = pair(); let begin = |id: &str, source: &str| w.run("b", &format!("echo '{{\"session_id\": \"{id}\", \"source\": \"{source}\"}}' | {EM} --home {} hook claude start", w.home()));
    begin("one", "resume"); let q = ask(&w, "a", "b", &body('1'), None); w.hook("b", "tool"); begin("two", "clear"); assert_eq!(state(&w, &q), "uncertain"); assert!(!shows(&inbox(&w, "b"), '1')); person(&w, "retry", &q);
    let (got, _) = read_all(&w, "b"); assert!(got.contains(&body('1')) && got.contains("may already be done")); assert_eq!(deliveries(&w, "b"), [injected(1)]);
    // Without a look in between: kept, given up, retried, and only then read.
    let q = ask(&w, "a", "b", &body('2'), None); w.hook("b", "tool"); begin("three", "clear"); person(&w, "retry", &q); let (got, _) = read_all(&w, "b"); assert!(got.contains(&body('2')) && got.contains("may already be done"));
}
/// What the person gives back is a new attempt. An answer that does not name it was meant for the old one.
#[test] fn an_answer_names_the_attempt_that_was_given_back() {
    let w = pair(); let begin = |id: &str| w.run("b", &format!("echo '{{\"session_id\": \"{id}\", \"source\": \"clear\"}}' | {EM} --home {} hook claude start", w.home()));
    let q = ask(&w, "a", "b", "Which port?", None); w.hook("b", "tool"); begin("two"); person(&w, "retry", &q); assert_eq!(state(&w, &q), "open");
    let got = inbox(&w, "b"); assert!(got.contains("attempt=\"2\"") && got.contains(&format!("id {q} and attempt 2")), "{got}");
    let old = w.tool("b", "answer", json!({"id": q, "text": "80"})); assert!(old.contains("now attempt 2 counts") && state(&w, &q) == "open", "{old}");
    w.tool("b", "answer", json!({"id": q, "text": "8080", "attempt": 2})); assert_eq!(state(&w, &q), "answered");
}
/// Agents that were told in one text to look first and then to begin did finished work again. So a task that is given back is a question first.
#[test] fn a_task_that_was_given_back_is_a_question_first() {
    let w = pair(); let begin = |id: &str| w.run("b", &format!("echo '{{\"session_id\": \"{id}\", \"source\": \"clear\"}}' | {EM} --home {} hook claude start", w.home()));
    let r = w.tool("a", "task", json!({"to": "b", "text": "Make the build"})); let q = r[r.find("msg_").unwrap()..].split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap().to_string();
    inbox(&w, "b"); let first = w.tool("b", "answer", json!({"id": q, "outcome": "accepted"})); assert!(first.contains("You may begin"), "{first}"); begin("two"); person(&w, "retry", &q);
    let say = |attempt: i64, l: &[(&str, Option<&str>)]| w.tools("b", &l.iter().map(|(o, t)| ("answer", json!({"id": q, "attempt": attempt, "outcome": o, "text": t}))).collect::<Vec<_>>());
    let got = inbox(&w, "b"); for x in ["was this task done? Do not begin before", "they want it done if it is not done yet", "It was given to you first ", "`not_done`", " and attempt 2"] { assert!(got.contains(x), "{x}: {got}"); } for x in ["you may do now", "It is a task."] { assert!(!got.contains(x), "{x}: {got}"); }
    // No text opens it, only the answer to the question; and that needs to say what was seen.
    let r = say(2, &[("accepted", None), ("accepted", Some("I have no record of it")), ("not_done", None), ("accepted", None)]);
    for i in [0, 1, 3] { assert!(r[i].contains("do not begin") && !r[i].contains("You may begin"), "{r:?}"); } assert!(r[2].contains("where you looked"), "{r:?}"); assert_eq!(state(&w, &q), "open");
    let r = say(2, &[("not_done", Some("No build in the log")), ("accepted", None), ("accepted", None)]);
    assert!(r[0].contains("send `accepted` with attempt 2") && !r[0].contains("You may begin") && r[1].contains("You may begin") && r[2].contains("You may begin"), "{r:?}"); assert_eq!(state(&w, &q), "accepted");
    // Interrupted again, a finding is for the person as before; and what was seen for one attempt does not count for the next.
    begin("three"); assert!(inbox(&w, "b").contains("Was this task done? Do not do it now.")); let r = say(2, &[("not_done", Some("Still none"))]); assert!(r[0].contains("The person decides now"), "{r:?}");
    let o = in_terminal(&["--home", &w.home(), "retry", &q, "2", "1"]).stdin(std::process::Stdio::null()).output().unwrap(); assert!(String::from_utf8_lossy(&o.stdout).contains("Done"), "{o:?}");
    inbox(&w, "b"); let r = say(3, &[("accepted", None), ("unclear", Some("No trace"))]); assert!(r[0].contains("do not begin") && r[1].contains("is declined"), "{r:?}"); assert_eq!(state(&w, &q), "declined"); // unclear is no dead end
}
/// Each part works alone; this mixes them. What is closed is never shown afterwards, and everything else arrives whole.
#[test] fn mixed_at_random_nothing_closed_is_shown_and_the_rest_arrives() {
    std::thread::scope(|s| { let from = std::env::var("EM_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1u64); for seed in from..from + 6 { s.spawn(move || {
        let w = pair(); let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15); let mut dice = |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
        let (mut sent, mut closed, mut seen, mut log) = (vec![], std::collections::HashSet::new(), String::new(), vec![]); let marks: Vec<char> = "ABCDEFGH".chars().collect();
        for step in 0..26 {
            let out = match dice(9) {
                0..=2 if sent.len() < marks.len() => { let m = marks[sent.len()]; let t = format!("{m}😀").repeat([20, 1900, 4000][dice(3) as usize]); let q = if dice(4) == 0 { tell(&w, &t); None } else { Some(ask(&w, "a", "b", &t, None)) }; log.push(format!("send {m}")); sent.push((m, t, q)); continue }
                3 => { let open: Vec<_> = sent.iter().filter(|s| s.2.is_some() && !closed.contains(&s.0)).collect(); if !open.is_empty() { let s = open[dice(open.len() as u64) as usize]; let id = s.2.as_ref().unwrap(); if dice(3) == 0 { person(&w, "close", id) } else { cancel(&w, id) } closed.insert(s.0); log.push(format!("close {}", s.0)); } continue }
                4 | 5 => { log.push("tool".into()); put(&w.hook("b", "tool")).unwrap_or_default() } 6 => { log.push("stop".into()); put(&w.hook("b", "stop")).unwrap_or_default() }
                7 => { std::thread::sleep(Duration::from_millis(dice(2200))); continue } _ => { log.push("inbox".into()); inbox(&w, "b") }
            };
            assert!(units(&out) < HOST || log.last().unwrap() == "inbox"); for m in &closed { assert!(out.matches(*m).count() < 200, "seed {seed}, step {step}: {m} was closed; {log:?}"); } seen += &out.split_once("\n\n").filter(|_| out.starts_with("Part ")).map_or(out.clone(), |x| x.1.to_string());
        }
        // Then it reads until nothing new comes.
        let t = Instant::now(); while deliveries(&w, "b").iter().any(|d| d.0 == "queued" || d.0 == "claimed") { assert!(t.elapsed() < Duration::from_secs(40), "seed {seed}: {:?} {log:?}", deliveries(&w, "b")); let out = inbox(&w, "b"); for m in &closed { assert!(out.matches(*m).count() < 200, "seed {seed}, at the end: {m}; {log:?}"); } seen += &out.split_once("\n\n").filter(|_| out.starts_with("Part ")).map_or(out.clone(), |x| x.1.to_string()); if out.starts_with("Nothing") { std::thread::sleep(Duration::from_millis(400)); } }
        for (m, t, _) in &sent { if !closed.contains(m) { assert!(seen.contains(t), "seed {seed}: {m} did not arrive whole; {log:?}"); } }
        assert!(deliveries(&w, "b").iter().all(|d| d.0 == "injected" || d.0 == "expired"), "{:?}", deliveries(&w, "b"));
    }); } });
}
