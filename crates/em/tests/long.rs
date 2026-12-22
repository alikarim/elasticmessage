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
