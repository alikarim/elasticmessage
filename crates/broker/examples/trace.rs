//! The driver of tests/behaviour for this broker: one JSON question per line in, one answer per line out.
use em_broker::*;
use em_protocol::Refusal;
use serde_json::{Value, json};
use std::{collections::HashMap, io::{BufRead, Write}};
/// What the text says, as items. Peer text cannot start a line with our wrapper.
fn items(text: &str) -> Vec<Value> {
    let lines: Vec<&str> = text.lines().collect(); let starts: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].starts_with("<peer_message id=\"")).collect();
    starts.iter().enumerate().map(|(k, &i)| {
        let attr = |n: &str| lines[i].split(&format!(" {n}=\"")).nth(1).map(|x| x.split('"').next().unwrap().to_string()); let before = if i > 0 { lines[i - 1] } else { "" };
        if attr("from").as_deref() == Some("broker") { let l = lines[i + 1]; let again = l.starts_with(SAYS[0].1) && before.starts_with("You have not answered"); let mut v = if again { json!({"check": attr("reply_to")}) } else { json!({"notice": attr("reply_to")}) }; if again {} else if let Some(w) = SAYS.iter().find(|w| l.contains(w.1)) { v["says"] = json!(w.0); v["cause"] = json!(CAUSES.iter().find(|c| l.contains(c.1)).map(|c| c.0)); } if let Some(n) = attr("attempt") { v["attempt"] = json!(n.parse::<i64>().unwrap()); } return v; }
        let id = attr("id"); let mut v = if before.starts_with("You were interrupted") { json!({"owed": id, "interrupted": true}) } else if before.starts_with("You have not answered") { json!({"owed": id, "interrupted": false}) } else if before.starts_with("You needed that") { json!({"with": id}) } else { json!({"message": id, "repeat": attr("repeat").is_some()}) };
        if lines[i..*starts.get(k + 1).unwrap_or(&lines.len())].iter().any(|l| l.starts_with("This was given out before and may already be done")) { v["check_first"] = json!(true); } if attr("interrupted").is_some() { v["interrupted"] = json!(true); } if let Some(l) = attr("late") { v["late"] = json!(if l == "true" { "late" } else { "unknown" }); } if let Some(n) = attr("attempt") { v["attempt"] = json!(n.parse::<i64>().unwrap()); } v
    }).collect()
}
const SAYS: [(&str, &str); 11] = [("check", "Was this task done? Do not do it now."), ("not_seen", "was never given it."), ("maybe_seen", "may have seen it."), ("running", "may still be working on it"), ("unclear", "It is not known what"), ("overdue", "The person still has this."), ("with_person", "was interrupted or could not be reached"), ("given_back", "has given this back"), ("unwanted", "no longer wanted"), ("how_does_it_stand", "How does this stand?"), ("person_decides", "The person decides now about attempt")];
const CAUSES: [(&str, &str); 4] = [("undelivered", "not delivered in time."), ("not_accepted", "Nobody accepted it in time."), ("unresolved", "The time for its outcome is over."), ("time_unknown", "The computer restarted, and")];
fn find(b: &Broker, id: &str) -> Value { b.requests(&Caller::Operator, true).unwrap().as_array().unwrap().iter().find(|r| r["id"] == id).cloned().unwrap_or_default() }
fn main() -> anyhow::Result<()> {
    let d = std::env::temp_dir().join(new_id("em-trace-")); std::fs::create_dir_all(&d)?; let path = d.join("em.db"); let mut b = Broker::open(&path)?;
    let (mut pids, mut ids, mut claims) = (HashMap::<String, i64>::new(), HashMap::<String, String>::new(), HashMap::<String, Vec<Option<(i64, i64)>>>::new());
    for line in std::io::stdin().lock().lines() {
        let line = line?; let q: Value = match em_protocol::read(&line) { Ok(q) => q, Err(e) => { println!("{}", json!({"error": e.code})); std::io::stdout().flush()?; continue; } }; let s = |k: &str| q[k].as_str().unwrap_or("").to_string(); let at = q["at"].as_i64().unwrap_or(0); let label = s("session"); let no = |c| Err(Refusal { code: c, why: String::new() });
        b.advance(at)?;
        if q["op"] == "restart" { if q["computer"] == true { b.restarted(at, |_, _| false)?; b.tick(at, |_, _| false)?; } drop(b); b = Broker::open(&path)?; println!("{}", json!({"ok": null})); std::io::stdout().flush()?; continue; }
        // As the server does it: the caller is whoever the process belongs to.
        let who = pids.get(&label).map_or(Ok(Caller::Operator), |p| b.caller(&[(*p, 1)])); let who = match who { Ok(w) => w, Err(e) => { println!("{}", json!({"error": e.code})); std::io::stdout().flush()?; continue; } }; let sid = if let Caller::Agent { session, .. } = &who { Ok(session.clone()) } else { no("denied").map(|_: ()| String::new()) };
        // "all": the person has seen whatever is kept for the present attempt.
        let seen = |b: &Broker| if q["findings"] == "all" { let r = find(b, q["id"].as_str().unwrap_or("")); Some(r["findings_total"].as_u64().unwrap_or(0)) } else { q["findings"].as_u64() };
        let r: Result<Value, Refusal> = (|| Ok(match s("op").as_str() {
            "open" => { let o: Open = serde_json::from_value(json!({"name": q["agent"], "host": "h", "project": q["project"], "host_ref": q["conversation"], "tasks_from": q["tasks_from"]})).unwrap(); let p = pids.len() as i64 + 1; let v = b.open_session(&Caller::Operator, &o, (p, 1), at)?; pids.insert(label.clone(), p); ids.insert(label, v["session"].as_str().unwrap().into()); Value::Null }
            "conversation" => { b.set_ref(&sid?, &s("conversation"), at)?; Value::Null }
            "state" => { b.set_state(&sid?, &s("state"))?; Value::Null }
            "send" => { let mut m = q.clone(); for k in ["reply_to", "timing", "expires_in_s", "deliver_within_s", "start_within_s", "attempt"] { if m[k].is_null() { m.as_object_mut().unwrap().remove(k); } } let x = b.send(&who, serde_json::from_value(m).map_err(|e| Refusal { code: "invalid", why: e.to_string() })?, at)?; match x.facts { None => json!({"id": x.id, "repeat": x.repeat}), Some(f) if q["kind"] == "accept" => f, Some(mut f) => { f["created_at"] = find(&b, &x.id)["sent_at"].clone(); f["id"] = json!(x.id); f["repeat"] = json!(true); f } } }
            "pending" => json!(b.pending(&sid?, false, at)?.is_some()),
            "take" => { let t = b.take(&sid?, serde_json::from_value(q["point"].clone()).unwrap(), at)?; let mut l = t.as_ref().map(|t| items(&t.text)).unwrap_or_default(); let mut r = t.map(|t| t.items).unwrap_or_default().into_iter();
                let c = l.iter_mut().map(|v| { let i = r.next().unwrap(); assert_eq!(i.receipt.is_some(), v.get("message").or(v.get("notice")).is_some()); v["left"] = json!(i.left); if v.get("notice").or(v.get("check")).is_some() { v["state"] = i.what["state"].clone(); } if !i.what["open_tasks"].is_null() { v["open_tasks"] = i.what["open_tasks"].clone(); }
                    let t = i.what["type"].as_str().unwrap(); assert!(match t { "request" | "message" => v.get("message").is_some(), "reminder" => v.get("owed").or(v.get("with")).is_some(), "check" => v["says"] == "check" || v.get("check").is_some(), _ => v.get("notice").is_some() && v["says"] != "check" }, "{t}: {v}"); i.receipt }).collect(); assert!(r.next().is_none()); claims.insert(s("claim"), c); json!(l) }
            "confirm" | "release" => {
                let c = claims.get(&s("claim")).cloned().unwrap_or_default(); let r: Vec<(i64, i64)> = c.iter().enumerate().filter(|(i, _)| q["items"].as_array().is_none_or(|a| a.iter().any(|x| x == *i))).filter_map(|x| *x.1).collect();
                if q["op"] == "confirm" { b.confirm(&sid?, &r, at)?; } else { b.release(&sid?, &r, at)?; } Value::Null
            }
            "checked" => { b.checked(&who, &s("id"), match &q["attempt"] { Value::Null => None, n => Some(n.as_u64().filter(|n| *n > 0).ok_or(Refusal { code: "invalid", why: String::new() })?) }, &s("key"), &s("found"), &s("note"), at)?; Value::Null }
            "request" => { let r = b.requests(&who, true)?.as_array().unwrap().iter().find(|r| r["id"] == q["id"]).cloned().unwrap_or_default(); if r.is_null() { r } else { let mut v = json!({"state": r["state"], "attempt": r["attempt"], "cause": r["why"], "late": r["late"], "interrupted": r["interrupted"]}); if let Some(c) = r.get("checked") { v["checked"] = c.clone(); } else { assert!(r.get("findings").is_none() && !r["history"].to_string().contains("not_done")); } v } }
            "history" => { let r = find(&b, &s("id")); if r.is_null() { r } else { json!(r["history"].as_array().unwrap().iter().filter(|e| !["handed", "reminded", "restored", "progress", "check", "check_reminded", "not_done", "unclear"].contains(&e["event"].as_str().unwrap())).map(|e| json!([e["at"], if e["event"] == "opened" || e["event"] == "retried" { json!("open") } else { e["event"].clone() }, e["why"]])).collect::<Vec<_>>()) } }
            "sees" => b.requests(&who, true)?.as_array().unwrap().iter().find(|r| r["id"] == q["id"]).map_or(Value::Null, |r| r["shown"].clone()),
            "findings" => b.requests(&who, true)?.as_array().unwrap().iter().find(|r| r["id"] == q["id"]).and_then(|r| r["findings"].as_array()).map_or(Value::Null, |l| l.iter().map(|f| json!([f["attempt"], f["found"], f["note"]])).collect()),
            "tick" => { let gone: Vec<i64> = q["gone"].as_array().map(|a| a.iter().filter_map(|x| pids.get(x.as_str()?).copied()).collect()).unwrap_or_default(); b.tick(at, |p, _| !gone.contains(&p))?; Value::Null }
            "retry" => { b.retry(&Caller::Operator, &s("id"), q["attempt"].as_u64(), seen(&b), at)?; Value::Null }
            "close" => { b.close(&Caller::Operator, &s("id"), q["attempt"].as_u64(), seen(&b), at)?; Value::Null }
            "requests" => Value::Object(b.requests(&Caller::Operator, true)?.as_array().unwrap().iter().map(|r| (r["id"].as_str().unwrap().to_string(), r["state"].clone())).collect()),
            "agents" => Value::Object(b.agents(&Caller::Operator)?.as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap().to_string(), r["state"].clone())).collect()),
            "messages" => {
                let of = match q["of"].as_str() { None => None, Some(id) => { let mut p = Page::default(); loop { let v = b.messages(&Caller::Operator, &p).unwrap(); let l = v["messages"].as_array().unwrap(); if l.is_empty() { return Ok(Value::Null); } if let Some(m) = l.iter().find(|m| m["id"] == id) { break m["seq"].as_i64(); } p.before = l[0]["seq"].as_i64(); } } };
                let v = b.messages(&who, &Page { after: of.filter(|_| q["side"] == "after"), before: of.filter(|_| q["side"] == "before"), limit: q["limit"].as_i64() })?;
                json!({"items": v["messages"].as_array().unwrap().iter().map(|m| if m["from"] == "broker" { json!({"notice": m["reply_to"]}) } else { json!({"message": m["id"]}) }).collect::<Vec<_>>(), "more": v["more"]})
            }
            "stored" => {
                let (mut p, mut all) = (Page { limit: Some(200), ..Page::default() }, Vec::<Value>::new());
                loop { let v = b.messages(&Caller::Operator, &p)?; let l = v["messages"].as_array().unwrap(); if l.is_empty() { break; } p.before = l[0]["seq"].as_i64(); all.extend(l.iter().cloned()); }
                all.sort_by_key(|m| m["seq"].as_i64());
                all.iter().find(|m| m["id"] == q["id"]).map_or(Value::Null, |m| { let or = |k: &str, d: Value| if m[k].is_null() { d } else { m[k].clone() };
                    json!({"from": m["from"], "to": m["to"], "kind": m["kind"], "parts": m["parts"], "reply_to": m["reply_to"], "thread": all.iter().find(|x| x["thread"] == m["thread"]).unwrap()["id"], "hops": or("hops", json!(0)), "timing": or("timing", json!("soon")), "attempt": or("attempt", json!(1)), "expires_in_s": m["expires_in_s"], "deliver_within_s": m["deliver_within_s"], "start_within_s": m["start_within_s"]}) })
            }
            x => panic!("unknown op {x}"),
        }))();
        println!("{}", match r { Ok(v) => json!({"ok": v}), Err(e) => json!({"error": e.code}) }); std::io::stdout().flush()?;
    }
    drop(b); std::fs::remove_dir_all(&d)?; Ok(())
}
