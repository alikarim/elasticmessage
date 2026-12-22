//! The driver of tests/behaviour for this broker: one JSON question per line in, one answer per line out.
use em::broker::*;
use em_protocol::Refusal;
use serde_json::{Value, json};
use std::{collections::HashMap, io::{BufRead, Write}};
/// What the text says, as items. Peer text cannot start a line with our wrapper.
fn items(text: &str) -> Vec<Value> {
    let lines: Vec<&str> = text.lines().collect(); let starts: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].starts_with("<peer_message id=\"")).collect();
    starts.iter().enumerate().map(|(k, &i)| {
        let attr = |n: &str| lines[i].split(&format!(" {n}=\"")).nth(1).map(|x| x.split('"').next().unwrap().to_string()); let before = if i > 0 { lines[i - 1] } else { "" };
        if attr("from").as_deref() == Some("broker") { return json!({"notice": attr("reply_to")}); }
        let id = attr("id"); let mut v = if before.starts_with("You were interrupted") { json!({"owed": id, "interrupted": true}) } else if before.starts_with("You have not answered") { json!({"owed": id, "interrupted": false}) } else if before.starts_with("You needed that") { json!({"with": id}) } else { json!({"message": id, "repeat": attr("repeat").is_some()}) };
        if lines[i..*starts.get(k + 1).unwrap_or(&lines.len())].iter().any(|l| l.starts_with("This was given out before and may already be done")) { v["check_first"] = json!(true); } v
    }).collect()
}
fn main() -> anyhow::Result<()> {
    let d = std::env::temp_dir().join(new_id("em-trace-")); std::fs::create_dir_all(&d)?; let path = d.join("em.db"); let mut b = Broker::open(&path)?;
    let (mut pids, mut ids, mut claims) = (HashMap::<String, i64>::new(), HashMap::<String, String>::new(), HashMap::<String, Vec<(i64, i64)>>::new());
    for line in std::io::stdin().lock().lines() {
        let line = line?; let q: Value = match em_protocol::read(&line) { Ok(q) => q, Err(e) => { println!("{}", json!({"error": e.code})); std::io::stdout().flush()?; continue; } }; let s = |k: &str| q[k].as_str().unwrap_or("").to_string(); let at = q["at"].as_i64().unwrap_or(0); let label = s("session"); let no = |c| Err(Refusal { code: c, why: String::new() });
        if q["op"] == "restart" { drop(b); b = Broker::open(&path)?; println!("{}", json!({"ok": null})); std::io::stdout().flush()?; continue; }
        // As the server does it: the caller is whoever the process belongs to.
        let who = pids.get(&label).map_or(Ok(Caller::Operator), |p| b.caller(&[(*p, 1)])); let who = match who { Ok(w) => w, Err(e) => { println!("{}", json!({"error": e.code})); std::io::stdout().flush()?; continue; } }; let sid = if let Caller::Agent { session, .. } = &who { Ok(session.clone()) } else { no("denied").map(|_: ()| String::new()) };
        let r: Result<Value, Refusal> = (|| Ok(match s("op").as_str() {
            "open" => { let o: Open = serde_json::from_value(json!({"name": q["agent"], "host": "h", "project": q["project"], "host_ref": q["conversation"], "tasks_from": q["tasks_from"]})).unwrap(); let p = pids.len() as i64 + 1; let v = b.open_session(&Caller::Operator, &o, (p, 1), at)?; pids.insert(label.clone(), p); ids.insert(label, v["session"].as_str().unwrap().into()); Value::Null }
            "conversation" => { b.set_ref(&sid?, &s("conversation"), at)?; Value::Null }
            "state" => { b.set_state(&sid?, &s("state"))?; Value::Null }
            "send" => { let mut m = q.clone(); for k in ["reply_to", "timing", "expires_in_s"] { if m[k].is_null() { m.as_object_mut().unwrap().remove(k); } } let x = b.send(&who, serde_json::from_value(m).map_err(|e| Refusal { code: "invalid", why: e.to_string() })?, at)?; json!({"id": x.id, "repeat": x.repeat}) }
            "pending" => json!(b.pending(&sid?, false, at)?.is_some()),
            "take" => { let t = b.take(&sid?, serde_json::from_value(q["point"].clone()).unwrap(), at)?; claims.insert(s("claim"), t.as_ref().map(|t| t.receipt.clone()).unwrap_or_default()); json!(t.map(|t| items(&t.text)).unwrap_or_default()) }
            "confirm" => { b.confirm(&sid?, claims.get(&s("claim")).map_or(&[][..], |v| v), at)?; Value::Null }
            "tick" => { let gone: Vec<i64> = q["gone"].as_array().map(|a| a.iter().filter_map(|x| pids.get(x.as_str()?).copied()).collect()).unwrap_or_default(); b.tick(at, |p, _| !gone.contains(&p))?; Value::Null }
            "retry" => { b.retry(&Caller::Operator, &s("id"), at)?; Value::Null }
            "close" => { b.close(&Caller::Operator, &s("id"), at)?; Value::Null }
            "requests" => Value::Object(b.requests(&Caller::Operator, true)?.as_array().unwrap().iter().map(|r| (r["id"].as_str().unwrap().to_string(), r["state"].clone())).collect()),
            "agents" => Value::Object(b.agents(&Caller::Operator)?.as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap().to_string(), r["state"].clone())).collect()),
            "messages" => {
                let of = match q["of"].as_str() { None => None, Some(id) => { let mut p = Page::default(); loop { let v = b.messages(&Caller::Operator, &p).unwrap(); let l = v["messages"].as_array().unwrap(); if l.is_empty() { return Ok(Value::Null); } if let Some(m) = l.iter().find(|m| m["id"] == id) { break m["seq"].as_i64(); } p.before = l[0]["seq"].as_i64(); } } };
                let v = b.messages(&who, &Page { after: of.filter(|_| q["side"] == "after"), before: of.filter(|_| q["side"] == "before"), limit: q["limit"].as_i64() })?;
                json!({"items": v["messages"].as_array().unwrap().iter().map(|m| if m["from"] == "broker" { json!({"notice": m["reply_to"]}) } else { json!({"message": m["id"]}) }).collect::<Vec<_>>(), "more": v["more"]})
            }
            x => panic!("unknown op {x}"),
        }))();
        println!("{}", match r { Ok(v) => json!({"ok": v}), Err(e) => json!({"error": e.code}) }); std::io::stdout().flush()?;
    }
    drop(b); std::fs::remove_dir_all(&d)?; Ok(())
}
