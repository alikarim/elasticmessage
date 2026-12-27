//! Whole conversations through the broker, one after another: ask, take, confirm, answer, take, confirm. Does it get slower?
//! cargo run --release -p em --example sustained -- 20000
use em_broker::*;
use em_protocol::{Kind, Part, Timing};
fn main() {
    let n: i64 = std::env::args().nth(1).map_or(20_000, |x| x.parse().unwrap()); let d = std::env::var("EM_DIR").map(Into::into).unwrap_or_else(|_| std::env::temp_dir()).join(new_id("em-run-")); std::fs::create_dir_all(&d).unwrap(); let b = Broker::open(&d.join("em.db")).unwrap();
    let s: Vec<(String, Caller)> = (0..2).map(|i| { let v = b.open_session(&Caller::Operator, &Open { name: format!("a{i}"), host: "t".into(), project: "/p".into(), host_ref: None, tasks_from: vec![] }, (i + 10, 1), 0).unwrap(); let s = v["session"].as_str().unwrap().to_string(); (s.clone(), Caller::Agent { session: s, name: format!("a{i}") }) }).collect();
    let draft = |kind, to: &str, text: String, about: Option<String>| Draft { id: None, to: if to.is_empty() { vec![] } else { vec![to.into()] }, kind, parts: vec![Part::Text { text }], reply_to: about, timing: Timing::Soon, expires_in_s: None, deliver_within_s: None, start_within_s: None, attempt: None };
    let hand = |i: usize, now| { let t = b.take(&s[i].0, Point::Inbox, now).unwrap().unwrap(); b.confirm(&s[i].0, &t.receipt, now).unwrap(); t.text }; let mut v = vec![];
    println!("conversations  messages/s  p95 ms for one conversation  MB on disk (with journal)");
    for i in 0..n {
        let now = i * 4; let t = std::time::Instant::now(); // at 15 a minute: below the rate limit
        let q = b.send(&s[0].1, draft(Kind::Ask, "a1", format!("question {i} {}", "x".repeat(300)), None), now).unwrap().id; hand(1, now); b.send(&s[1].1, draft(Kind::Reply, "", format!("answer {i}"), Some(q)), now).unwrap(); assert!(hand(0, now).contains(&format!("answer {i}"))); b.tick(now, |_, _| true).unwrap();
        v.push(t.elapsed().as_secs_f64() * 1000.0);
        if (i + 1) % (n / 5) == 0 { let total: f64 = v.iter().sum(); v.sort_by(f64::total_cmp); let mb: u64 = std::fs::read_dir(&d).unwrap().map(|f| f.unwrap().metadata().unwrap().len()).sum(); println!("{:>13}  {:>10.0}  {:>27.2}  {:>10.1}", i + 1, 2.0 * v.len() as f64 / total * 1000.0, v[v.len() * 95 / 100], mb as f64 / 1e6); v.clear(); }
    }
    drop(b); std::fs::remove_dir_all(&d).unwrap();
}
