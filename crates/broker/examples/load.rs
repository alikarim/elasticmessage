//! How the broker behaves as its store grows. Closed history is written directly; what is measured goes through the broker.
//! cargo run --release -p em-broker --example load -- 1000 10000 100000 1000000
use em_broker::*;
use em_protocol::{Kind, Part, Timing};
use std::time::Instant;
fn draft(kind: Kind, to: &str, text: String, about: Option<String>) -> Draft { Draft { id: None, to: if to.is_empty() { vec![] } else { vec![to.into()] }, kind, parts: vec![Part::Text { text }], reply_to: about, timing: Timing::Soon, expires_in_s: None, deliver_within_s: None, start_within_s: None, attempt: None } }
fn ms(n: usize, mut f: impl FnMut(usize)) -> (f64, f64) { let mut v: Vec<f64> = (0..n).map(|i| { let t = Instant::now(); f(i); t.elapsed().as_secs_f64() * 1000.0 }).collect(); v.sort_by(f64::total_cmp); (v[n / 2], v[n * 95 / 100]) }
fn memory() -> f64 { let mut u: libc::rusage = unsafe { std::mem::zeroed() }; unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u); } u.ru_maxrss as f64 / 1e6 }
fn main() {
    let pending: i64 = std::env::var("PENDING").ok().and_then(|x| x.parse().ok()).unwrap_or(10);
    println!("messages  pending  MB on disk  open ms  | median/p95 ms: send  take  answer  tick  is-anything-pending  status | peak MB of memory");
    for n in std::env::args().skip(1).map(|x| x.parse::<i64>().unwrap()) {
        let d = std::env::temp_dir().join(new_id("em-load-")); std::fs::create_dir_all(&d).unwrap(); let p = d.join("em.db"); drop(Broker::open(&p).unwrap());
        { let c = rusqlite::Connection::open(&p).unwrap(); c.execute_batch(&format!("PRAGMA synchronous=OFF; BEGIN; INSERT INTO agents VALUES('a0','/p'),('a1','/p'); INSERT INTO sessions(id,agent,host,host_ref,pid,pid_start,state) VALUES('ses_old0','a0','t','x',1,1,'gone'),('ses_old1','a1','t','x',2,1,'gone');
            WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM k WHERE i<{n}) INSERT INTO messages SELECT i, printf('msg_H%010d',i), printf('thr_H%010d',(i+1)/2), CASE i%2 WHEN 1 THEN 'a0' ELSE 'a1' END, CASE i%2 WHEN 1 THEN 'ask' ELSE 'reply' END, CASE i%2 WHEN 1 THEN NULL ELSE printf('msg_H%010d',i-1) END,
              json_object('v','em/0.3','id',printf('msg_H%010d',i),'seq',i,'thread',printf('thr_H%010d',(i+1)/2),'from',CASE i%2 WHEN 1 THEN 'a0' ELSE 'a1' END,'to',json_array(CASE i%2 WHEN 1 THEN 'a1' ELSE 'a0' END),'kind',CASE i%2 WHEN 1 THEN 'ask' ELSE 'reply' END,'reply_to',CASE i%2 WHEN 1 THEN NULL ELSE printf('msg_H%010d',i-1) END,'parts',json_array(json_object('type','text','text',printf('%0400d',i))),'created_at','2026-01-01T00:00:00Z'), hex(randomblob(32)), 1000+i/10, CASE i%2 WHEN 1 THEN 2800+i/10 END FROM k;
            INSERT INTO deliveries(message_seq,recipient,state,claimed_by,claim_gen) SELECT seq, CASE sender WHEN 'a0' THEN 'a1' ELSE 'a0' END,'injected',CASE sender WHEN 'a0' THEN 'ses_old1' ELSE 'ses_old0' END,1 FROM messages;
            INSERT INTO obligations(message_seq,debtor,state,handed_to,closed_by) SELECT seq,'a1','answered','ses_old1',seq+1 FROM messages WHERE kind='ask' AND seq<{n};
            INSERT INTO obligation_events(message_seq,event,cause,at) SELECT o.message_seq,e.column1,'x',1000 FROM obligations o, (VALUES('opened'),('handed'),('answered')) e; COMMIT; PRAGMA wal_checkpoint(TRUNCATE);")).unwrap(); }
        let size = std::fs::metadata(&p).unwrap().len() as f64 / 1e6; let mut now = 1_000_000i64; let t = Instant::now(); let b = Broker::open(&p).unwrap(); 
        let s: Vec<String> = (0..2).map(|i| { let v = b.open_session(&Caller::Operator, &Open { name: format!("a{i}"), host: "t".into(), project: "/p".into(), host_ref: Some("x".into()), tasks_from: vec!["a0".into()] }, (i + 10, 1), now).unwrap(); let s = v["session"].as_str().unwrap().to_string(); b.set_state(&s, "idle").unwrap(); s }).collect(); let open = t.elapsed().as_secs_f64() * 1000.0;
        let me = |i: usize| Caller::Agent { session: s[i].clone(), name: format!("a{i}") };
        for i in 0..pending { b.send(&me(0), draft(Kind::Task, "a1", format!("waiting {i}"), None), now + i * 60).unwrap(); } now += pending * 60; while let Some(t) = b.take(&s[1], Point::Inbox, now).unwrap() { if t.receipt.is_empty() { break; } b.confirm(&s[1], &t.receipt, now).unwrap(); }
        let mut ids = vec![]; let send = ms(60, |i| ids.push(b.send(&me(0), draft(Kind::Ask, "a1", format!("q{i}"), None), now + i as i64 * 60).unwrap().id)); now += 3600;
        // What a hook does on every tool call, first with something waiting and then without.
        let take = ms(60, |_| { if let Some(t) = b.take(&s[1], Point::Working, now).unwrap() { b.confirm(&s[1], &t.receipt, now).unwrap(); } });
        let answer = ms(60, |i| { b.send(&me(1), draft(Kind::Reply, "", format!("r{i}"), Some(ids[i].clone())), now).unwrap(); }); b.set_state(&s[1], "idle").unwrap();
        let tick = ms(60, |i| b.tick(now + i as i64, |_, _| true).unwrap()); let wait = ms(60, |_| { b.pending(&s[0], true, now).unwrap(); }); let status = ms(20, |_| { b.requests(&Caller::Operator, false).unwrap(); });
        let f = |x: (f64, f64)| format!("{:.2}/{:.2}", x.0, x.1); println!("{n:>8}  {pending:>7}  {size:>8.1}  {open:>8.1}  |  {}  {}  {}  {}  {}  {}  |  {:.0}", f(send), f(take), f(answer), f(tick), f(wait), f(status), memory());
        drop(b); let _ = std::fs::remove_dir_all(&d);
    }
}
