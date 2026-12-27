//! The agents' side: MCP tools over stdio. The host starts this outside its command sandbox, so no sandbox is opened for us.
use em_client::{Client, held::Held, taken::{Taken, check, passed}};
use serde_json::{Value, json};
use std::{collections::HashMap, io::{BufRead, Write}, time::Duration};

fn tools() -> Value {
    let t = |name: &str, about: &str, props: Value, need: &[&str]| json!({"name": name, "description": about, "inputSchema": {"type": "object", "properties": props, "required": need}});
    let s = |d: &str| json!({"type": "string", "description": d});
    let to = s("Agent name, see `agents`"); let limit = |d: &str| json!({"type": "integer", "minimum": 1, "description": d});
    let about_attempt = limit("With `about`: the attempt that is named in the text of that request, if one is named");
    let deliver = limit("Seconds. Not delivered by then, it is not delivered at all, and you are told");
    json!([
        t("ask", "Ask another agent a question that it can answer without changing anything; for anything else use `task`. The answer is brought to you later; do not wait or poll.", json!({"to": to, "text": s("The question"), "about": s("Id of a request you owe, if you need this to answer it"), "attempt": about_attempt, "deliver_within_s": deliver, "expires_in_s": limit("Seconds until the question is over without an answer. 1800 if left out")}), &["to", "text"]),
        t("tell", "Tell one or more agents something. No answer is owed. Name only those who need it: each of them has to stop and read it.", json!({"to": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "Agent names, see `agents`. Only [\"*\"] is everyone who is running in this project"}, "text": s("What to say"), "about": s("Id of the message this is about"), "deliver_within_s": deliver}), &["to", "text"]),
        t("task", "Ask another agent to do work, which includes running anything that changes something. Works only where the person allowed it.", json!({"to": to, "text": s("The work"), "about": s("Id of a request you owe, if you need this to answer it"), "attempt": about_attempt, "deliver_within_s": deliver, "start_within_s": limit("Seconds. Set it only for work that must not begin late: the agent then has to ask for permission in this time before it begins"), "expires_in_s": limit("Seconds. A deadline, not an estimate: without a result by then the person decides, but nothing is stopped")}), &["to", "text"]),
        t("answer", "Answer a request another agent sent you.", json!({"id": s("Id of the request"), "text": s("Only what the request needs. Nothing about the person, other projects, or credentials. Left out when declining, not needed for accepted"), "reason": {"type": "string", "enum": em_protocol::REASONS.map(|r| r.0), "description": "Only for declined, and required there"}, "outcome": {"type": "string", "enum": ["reply", "declined", "failed", "accepted", "progress", "done", "not_done", "unclear"], "description": "For a question: reply (default), declined, failed. For a task: accepted, progress, done, declined, failed. Only if you were asked whether a task was done: done, not_done, unclear."}, "attempt": {"type": "integer", "minimum": 1, "description": "The attempt that is named in the text of the request, if one is named"}}), &["id"]),
        t("cancel", "Withdraw a request you sent.", json!({"id": s("Id of your request"), "text": s("Why")}), &["id"]),
        t("inbox", "Read messages that are waiting for you. Use it when Elastic Message says there are some.", json!({}), &[]),
        t("agents", "List the agents here and what they are doing.", json!({}), &[]),
    ])
}
/// What remains to be done once the host has the result: only then was it handed over.
enum After { Confirm(Taken), Part(Held, usize) }
impl After {
    fn run(self, c: &Client) {
        match self {
            After::Confirm(t) => { let _ = c.confirm(&t.receipt(), Duration::from_secs(5)); }
            After::Part(mut h, end) => { h.read = end; h.reminded = false; if h.save().is_ok() && h.confirm(c).is_ok() && end == h.text.len() { h.drop(); } }
        }
    }
}
/// How many bytes a text takes inside JSON.
fn size(s: &str) -> usize { s.chars().map(|c| match c { '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2, '\0'..='\u{1f}' => 6, c => c.len_utf8() }).sum() }
/// The ends of the parts of at most `max` bytes each.
fn parts(s: &str, max: usize) -> Vec<usize> {
    let (mut ends, mut n) = (vec![], 0);
    for (i, c) in s.char_indices() { let w = size(c.encode_utf8(&mut [0; 4])); if n > 0 && n + w > max { ends.push(i); n = 0; } n += w; }
    ends.push(s.len()); ends
}
const OUTDATED: &str = "A long text that was waiting for you is left out: a request in it has been closed or given to the person meanwhile. Do not act on any part of it that you have read. What holds now:";
const LATE: &str = "The rest of the long text is left out: the time for it is over. What you have read of it is complete.";
fn part(h: Held, page: usize, note: &str) -> (String, Option<After>) {
    // The rest is for the line in front.
    let ends = parts(&h.text, page.saturating_sub(600).max(100)); let end = *ends.iter().find(|e| **e > h.read).unwrap_or(&h.text.len()); let (n, of) = (ends.iter().position(|e| *e == end).unwrap_or(0) + 1, ends.len());
    let text = if of == 1 { format!("{note}{}", h.text) } else { format!("Part {n} of {of} of a long text with messages from other agents.{}{}{}{}\n\n{}", if note.is_empty() { "" } else { " " }, note.trim_end(), if n > 1 { " It goes on where the last part stopped, inside the same <peer_message> block." } else { "" }, if n < of { " Call `inbox` again for the next part before you act on it." } else { "" }, &h.text[h.read..end]) };
    (text, Some(After::Part(h, end)))
}
fn inbox(c: &Client, page: usize) -> anyhow::Result<(String, Option<After>)> {
    let limit = Duration::from_secs(5); let mut note = String::new();
    if let Some(mut h) = c.held(limit)? {
        if h.read == h.text.len() { h.confirm(c)?; h.drop(); } // the confirmation did not get through
        // This is the last moment at which a closure keeps the text back. A later one arrives as a message of its own.
        else if h.outdated(c)? { h.drop(); note = format!("{OUTDATED}\n\n"); }
        else if h.read > 0 || h.fresh() {
            let late = h.in_time(c)?; if h.read < h.text.len() { return Ok(part(h, page, "")); }
            h.confirm(c)?; if late && h.read > 0 { note = format!("{LATE}\n\n"); } h.drop();
        } else { h.drop(); }
    }
    let Some(taken) = c.take("inbox", limit)? else { return Ok((format!("{note}Nothing is waiting, and you owe no answers."), None)) };
    let t = taken.text(); if size(&t) + size(&note) <= page { return Ok((note + &t, Some(After::Confirm(taken)))); }
    Ok(part(c.hold(&taken, false, limit)?, page, &note))
}
/// With a start limit, the permission comes with a check for the command that does the work. Agents like to read first, and then put it only there.
/// Whoever asks again gets the same permission: only the first `accept` of an attempt has one (S2).
fn accept(c: &Client, id: Option<&str>, attempt: &Value, mine: &mut HashMap<String, String>) -> anyhow::Result<String> {
    let own = mine.entry(json!([id, attempt.as_u64().unwrap_or(1)]).to_string()).or_insert_with(|| em_protocol::new_id("msg_"));
    let asked = passed(); let r = c.call("message.send", json!({"id": own, "attempt": attempt, "kind": "accept", "to": [], "parts": [{"type": "text", "text": "Accepted."}], "reply_to": id}))?;
    let mut t = format!("{}. {}", r["id"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or(""));
    if let (Some(left @ 1..), Some(program)) = (r["left_ms"].as_u64(), std::env::current_exe().ok().and_then(|e| e.to_str().map(String::from))) {
        t += &format!("\nThe person who runs you wants this: if a shell command does the work, put this check in front of that very command, on the same line, and do not run it without the check: `{} && `. Reading or looking first needs no check and does not replace it. It lets one command begin the work, and none after the time is over, for example if it was held up at a prompt.", check(&program, asked, Duration::from_millis(left), &format!("{}-{}", id.unwrap_or(""), attempt.as_u64().unwrap_or(1))));
    }
    Ok(t)
}
/// Under this the adapter remembers, for as long as the conversation lasts, that the receiver looked and did not find it done.
fn looked(a: &Value) -> String { json!(["looked", a["id"], a["attempt"]]).to_string() }
/// Did the person give this task out again, with this attempt? After an interruption it is with the person, and a finding goes there instead.
fn given_back(c: &Client, a: &Value) -> anyhow::Result<bool> {
    Ok(c.call("requests.list", json!({}))?.as_array().into_iter().flatten().any(|r| r["id"] == a["id"] && r["attempt"] == a["attempt"] && r["kind"] == "task" && r["state"] == "open"))
}
fn tool(c: &Client, name: &str, a: &Value, mine: &mut HashMap<String, String>) -> anyhow::Result<String> {
    let text = |k: &str| a[k].as_str().filter(|x| !x.is_empty());
    let send = |kind: &str, to: Vec<&str>, about: Option<&str>| -> anyhow::Result<String> {
        let r = c.call("message.send", json!({"kind": kind, "to": to, "parts": [{"type": "text", "text": text("text").unwrap_or("-")}], "reply_to": about, "deliver_within_s": a["deliver_within_s"], "start_within_s": a["start_within_s"], "expires_in_s": a["expires_in_s"], "attempt": a["attempt"]}))?;
        Ok(format!("{}. {}", r["id"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or("")))
    };
    match name {
        // A caller that names the field wrongly learns it here. Without this, the other one got a request that said nothing.
        "ask" | "task" | "tell" if text("text").is_none() => anyhow::bail!("say something in `text`; nothing was sent"),
        "ask" | "task" => send(name, text("to").into_iter().collect(), text("about")),
        "tell" => {
            // Also a single name as plain text, as the tool took it before.
            let mut to: Vec<&str> = match &a["to"] { Value::Array(l) => l.iter().filter_map(Value::as_str).collect(), _ => text("to").into_iter().collect() };
            let (mut here, mut away) = (vec![], vec![]); let all;
            if to.contains(&"*") {
                if to.len() > 1 { anyhow::bail!("`*` is everyone: use it alone, or name the agents; nothing was sent"); }
                all = c.call("participants.list", json!({}))?;
                for x in all.as_array().into_iter().flatten().filter(|x| x["you"] != true) { if x["state"] == "gone" { &mut away } else { &mut here }.extend(x["name"].as_str()); }
                if here.is_empty() { anyhow::bail!("no other agent is running here; nothing was sent"); }
                to = here;
            }
            let (n, names) = (to.len(), to.join(", ")); let r = send("inform", to, text("about"))?;
            Ok(format!("{r}{}{}", if n > 1 || a["to"][0] == "*" { format!(" Sent to {names}.") } else { String::new() }, if away.is_empty() { String::new() } else { format!(" Not running, and not told: {}.", away.join(", ")) }))
        }
        "cancel" => send("cancel", vec![], text("id")),
        "answer" if text("outcome") == Some("declined") => {
            let r = c.call("message.send", json!({"kind": "decline", "attempt": a["attempt"], "parts": [{"type": "data", "data": {"reason": text("reason").unwrap_or("")}}], "reply_to": text("id")}))?;
            Ok(format!("{}. {}{}", r["id"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or(""), if text("text").is_some() { " Only the reason was sent, not your text." } else { "" }))
        }
        // Permission needs no words. An agent that got an error here took it for a formality and began.
        // Given back: the task comes as a question first, and there is no permission before that is answered. The adapter sees that it was, not whether it is right.
        "answer" if text("outcome") == Some("accepted") && a["attempt"].as_u64() > Some(1) && !mine.contains_key(&looked(a)) && given_back(c, a)? =>
            anyhow::bail!("Not granted: do not begin. This was given out before, and the question comes first: was it done? Look, without changing anything, for what this work leaves behind. Then answer `done` with the result, `not_done` or `unclear`, and say in `text` where you looked and what you saw."),
        "answer" if matches!(text("outcome"), Some("not_done" | "unclear")) && a["attempt"].as_u64() > Some(1) && given_back(c, a)? => {
            if text("text").is_none() { anyhow::bail!("say in `text` where you looked and what you saw"); }
            if text("outcome") == Some("unclear") {
                let r = c.call("message.send", json!({"kind": "decline", "attempt": a["attempt"], "parts": [{"type": "data", "data": {"reason": "needs_person"}}], "reply_to": a["id"]}))?;
                return Ok(format!("{}. The task is declined, because only the person can decide it. Nothing more is owed. Do not do it. Only that reason was sent, not your text: tell the person here what you saw.", r["id"].as_str().unwrap_or("")));
            }
            mine.insert(looked(a), String::new());
            Ok(format!("Noted. That was the first step, and it does not end the request. The person gave this task out again and wants it done, so go on now with the second step, without asking: send `accepted` with attempt {}, and begin when the answer to that says so. If a part was done before, do only what is missing. Then answer `done` or `failed`.", a["attempt"])) }
        "answer" if text("outcome") == Some("accepted") => accept(c, text("id"), &a["attempt"], mine).map_err(|e| anyhow::anyhow!("Not granted: do not begin. {e}")),
        "answer" if matches!(text("outcome"), Some("not_done" | "unclear")) => {
            // The same key only as long as nobody knows whether it arrived: looking again and seeing the same is another finding.
            let once = json!(["found", text("id"), a["attempt"], text("outcome"), text("text")]).to_string(); let key = mine.entry(once.clone()).or_insert_with(|| em_protocol::new_id("fnd_")).clone();
            c.call("request.checked", json!({"key": key, "id": text("id"), "attempt": a["attempt"], "found": text("outcome"), "note": text("text")}))?; mine.remove(&once); Ok("Noted. The person decides now; do not begin it.".into()) }
        "answer" if text("text").is_none() => anyhow::bail!("say something in `text`"),
        "answer" => send(text("outcome").unwrap_or("reply"), vec![], text("id")),
        "agents" => Ok(c.call("participants.list", json!({}))?.as_array().into_iter().flatten().map(|a| format!("{}{}: {}, {}", a["name"].as_str().unwrap_or(""), if a["you"] == true { " (you)" } else { "" }, a["host"].as_str().unwrap_or(""), a["state"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")),
        _ => anyhow::bail!("no tool `{name}`"),
    }
}
/// `page`: the longest result, in bytes of JSON, that the host shows whole.
pub fn serve(c: &Client, page: usize) -> anyhow::Result<()> {
    let (mut out, mut mine) = (std::io::stdout(), HashMap::new());
    for l in std::io::stdin().lock().lines() {
        let Ok(q) = serde_json::from_str::<Value>(&l?) else { continue };
        if q["id"].is_null() { continue; }
        let mut after = None;
        let r = match q["method"].as_str().unwrap_or("") {
            "initialize" => Ok(json!({"protocolVersion": q["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "em", "version": env!("CARGO_PKG_VERSION")}})),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => Ok(match if q["params"]["name"] == "inbox" { inbox(c, page).map(|(t, a)| { after = a; t }) } else { tool(c, q["params"]["name"].as_str().unwrap_or(""), &q["params"]["arguments"], &mut mine) } { Ok(t) => json!({"content": [{"type": "text", "text": t}]}), Err(e) => json!({"content": [{"type": "text", "text": e.to_string()}], "isError": true}) }),
            m => Err(json!({"code": -32601, "message": format!("no method {m}")})),
        };
        let a = match r { Ok(r) => json!({"jsonrpc": "2.0", "id": q["id"], "result": r}), Err(e) => json!({"jsonrpc": "2.0", "id": q["id"], "error": e}) };
        writeln!(out, "{a}")?; out.flush()?;
        if let Some(x) = after { x.run(c); }
    }
    Ok(())
}
