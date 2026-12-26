//! The agents' side: MCP tools over stdio. The host starts this outside its command sandbox, so no sandbox is opened for us.
use em_client::{Client, held::Held};
use serde_json::{Value, json};
use std::{io::{BufRead, Write}, time::Duration};

fn tools() -> Value {
    let t = |name: &str, about: &str, props: Value, need: &[&str]| json!({"name": name, "description": about, "inputSchema": {"type": "object", "properties": props, "required": need}});
    let s = |d: &str| json!({"type": "string", "description": d});
    let to = s("Agent name, see `agents`");
    json!([
        t("ask", "Ask another agent a question that it can answer without changing anything; for anything else use `task`. The answer is brought to you later; do not wait or poll.", json!({"to": to, "text": s("The question"), "about": s("Id of a request you owe, if you need this to answer it")}), &["to", "text"]),
        t("tell", "Tell one or more agents something. No answer is owed. Name only those who need it: each of them has to stop and read it.", json!({"to": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "Agent names, see `agents`. Only [\"*\"] is everyone who is running in this project"}, "text": s("What to say"), "about": s("Id of the message this is about")}), &["to", "text"]),
        t("task", "Ask another agent to do work, which includes running anything that changes something. Works only where the person allowed it.", json!({"to": to, "text": s("The work"), "about": s("Id of a request you owe, if you need this to answer it")}), &["to", "text"]),
        t("answer", "Answer a request another agent sent you.", json!({"id": s("Id of the request"), "text": s("Only what the request needs. Nothing about the person, other projects, or credentials. Left out when declining, not needed for accepted"), "reason": {"type": "string", "enum": em_protocol::REASONS.map(|r| r.0), "description": "Only for declined, and required there"}, "outcome": {"type": "string", "enum": ["reply", "declined", "failed", "accepted", "progress", "done"], "description": "For a question: reply (default), declined, failed. For a task: accepted, progress, done, declined, failed."}}), &["id"]),
        t("cancel", "Withdraw a request you sent.", json!({"id": s("Id of your request"), "text": s("Why")}), &["id"]),
        t("inbox", "Read messages that are waiting for you. Use it when Elastic Message says there are some.", json!({}), &[]),
        t("agents", "List the agents here and what they are doing.", json!({}), &[]),
    ])
}
/// What remains to be done once the host has the result: only then was it handed over.
enum After { Confirm(Value), Part(Held, usize) }
impl After {
    fn run(self, c: &Client) {
        match self {
            After::Confirm(r) => { let _ = c.call("delivery.confirm", json!({"receipt": r})); }
            After::Part(mut h, end) => { h.read = end; h.reminded = false; if h.save().is_ok() && end == h.text.len() && c.call("delivery.confirm", json!({"receipt": h.receipt})).is_ok() { h.drop(); } }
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
fn part(h: Held, page: usize, note: &str) -> (String, Option<After>) {
    // The rest is for the line in front.
    let ends = parts(&h.text, page.saturating_sub(600).max(100)); let end = *ends.iter().find(|e| **e > h.read).unwrap_or(&h.text.len()); let (n, of) = (ends.iter().position(|e| *e == end).unwrap_or(0) + 1, ends.len());
    let text = if of == 1 { format!("{note}{}", h.text) } else { format!("Part {n} of {of} of a long text with messages from other agents.{}{}{}{}\n\n{}", if note.is_empty() { "" } else { " " }, note.trim_end(), if n > 1 { " It goes on where the last part stopped, inside the same <peer_message> block." } else { "" }, if n < of { " Call `inbox` again for the next part before you act on it." } else { "" }, &h.text[h.read..end]) };
    (text, Some(After::Part(h, end)))
}
fn inbox(c: &Client, page: usize) -> anyhow::Result<(String, Option<After>)> {
    let limit = Duration::from_secs(5); let mut note = String::new();
    if let Some(h) = c.held(limit)? {
        if h.read == h.text.len() { c.call("delivery.confirm", json!({"receipt": h.receipt}))?; h.drop(); } // the confirmation did not get through
        // This is the last moment at which a closure keeps the text back. A later one arrives as a message of its own.
        else if h.outdated(c)? { h.drop(); note = format!("{OUTDATED}\n\n"); }
        else if h.read > 0 || h.fresh() { return Ok(part(h, page, "")); } else { h.drop(); }
    }
    let r = c.call("delivery.take", json!({"point": "inbox"}))?;
    let Some(t) = r["text"].as_str() else { return Ok((format!("{note}Nothing is waiting, and you owe no answers."), None)) };
    if size(t) + size(&note) <= page { return Ok((note + t, Some(After::Confirm(r["receipt"].clone())))); }
    Ok(part(c.hold(t, &r["receipt"], false, limit)?, page, &note))
}
fn tool(c: &Client, name: &str, a: &Value) -> anyhow::Result<String> {
    let text = |k: &str| a[k].as_str().filter(|x| !x.is_empty());
    let send = |kind: &str, to: Vec<&str>, about: Option<&str>| -> anyhow::Result<String> {
        let r = c.call("message.send", json!({"kind": kind, "to": to, "parts": [{"type": "text", "text": text("text").unwrap_or(if kind == "accept" { "Accepted." } else { "-" })}], "reply_to": about}))?;
        Ok(format!("{}. {}", r["id"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or("")))
    };
    match name {
        // A caller that names the field wrongly learns it here. Without this, the other agent got a request that said nothing.
        "ask" | "task" | "tell" if text("text").is_none() => anyhow::bail!("say something in `text`; nothing was sent"),
        "ask" | "task" => send(name, text("to").into_iter().collect(), text("about")),
        "tell" => {
            // Also a single name as plain text, as the tool took it before.
            let mut to: Vec<&str> = match &a["to"] { Value::Array(l) => l.iter().filter_map(Value::as_str).collect(), _ => text("to").into_iter().collect() };
            let (mut here, mut away) = (vec![], vec![]); let all;
            if to.contains(&"*") {
                if to.len() > 1 { anyhow::bail!("`*` is everyone: use it alone, or name the agents; nothing was sent"); }
                all = c.call("agents.list", json!({}))?;
                for x in all.as_array().into_iter().flatten().filter(|x| x["you"] != true) { if x["state"] == "gone" { &mut away } else { &mut here }.extend(x["name"].as_str()); }
                if here.is_empty() { anyhow::bail!("no other agent is running here; nothing was sent"); }
                to = here;
            }
            let (n, names) = (to.len(), to.join(", ")); let r = send("inform", to, text("about"))?;
            Ok(format!("{r}{}{}", if n > 1 || a["to"][0] == "*" { format!(" Sent to {names}.") } else { String::new() }, if away.is_empty() { String::new() } else { format!(" Not running, and not told: {}.", away.join(", ")) }))
        }
        "cancel" => send("cancel", vec![], text("id")),
        "answer" if text("outcome") == Some("declined") => {
            let r = c.call("message.send", json!({"kind": "decline", "parts": [{"type": "data", "data": {"reason": text("reason").unwrap_or("")}}], "reply_to": text("id")}))?;
            Ok(format!("{}. {}{}", r["id"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or(""), if text("text").is_some() { " Only the reason was sent, not your text." } else { "" }))
        }
        "answer" if text("text").is_none() && text("outcome") != Some("accepted") => anyhow::bail!("say something in `text`"),
        "answer" => send(match text("outcome").unwrap_or("reply") { "accepted" => "accept", k => k }, vec![], text("id")),
        "agents" => Ok(c.call("agents.list", json!({}))?.as_array().into_iter().flatten().map(|a| format!("{}{}: {}, {}", a["name"].as_str().unwrap_or(""), if a["you"] == true { " (you)" } else { "" }, a["host"].as_str().unwrap_or(""), a["state"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")),
        _ => anyhow::bail!("no tool `{name}`"),
    }
}
/// `page`: the longest result, in bytes of JSON, that the host shows whole.
pub fn serve(c: &Client, page: usize) -> anyhow::Result<()> {
    let mut out = std::io::stdout();
    for l in std::io::stdin().lock().lines() {
        let Ok(q) = serde_json::from_str::<Value>(&l?) else { continue };
        if q["id"].is_null() { continue; }
        let mut after = None;
        let r = match q["method"].as_str().unwrap_or("") {
            "initialize" => Ok(json!({"protocolVersion": q["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "em", "version": env!("CARGO_PKG_VERSION")}})),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => Ok(match if q["params"]["name"] == "inbox" { inbox(c, page).map(|(t, a)| { after = a; t }) } else { tool(c, q["params"]["name"].as_str().unwrap_or(""), &q["params"]["arguments"]) } { Ok(t) => json!({"content": [{"type": "text", "text": t}]}), Err(e) => json!({"content": [{"type": "text", "text": e.to_string()}], "isError": true}) }),
            m => Err(json!({"code": -32601, "message": format!("no method {m}")})),
        };
        let a = match r { Ok(r) => json!({"jsonrpc": "2.0", "id": q["id"], "result": r}), Err(e) => json!({"jsonrpc": "2.0", "id": q["id"], "error": e}) };
        writeln!(out, "{a}")?; out.flush()?;
        if let Some(x) = after { x.run(c); }
    }
    Ok(())
}
