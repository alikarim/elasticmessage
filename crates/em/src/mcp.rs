//! The agents' side: MCP tools over stdio. The host starts this outside its command sandbox, so no sandbox is opened for us.
use crate::client::Client;
use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn tools() -> Value {
    let t = |name: &str, about: &str, props: Value, need: &[&str]| json!({"name": name, "description": about, "inputSchema": {"type": "object", "properties": props, "required": need}});
    let s = |d: &str| json!({"type": "string", "description": d});
    let to = s("Agent name, see `agents`");
    json!([
        t("ask", "Ask another agent a question that it can answer without changing anything; for anything else use `task`. The answer is brought to you later; do not wait or poll.", json!({"to": to, "text": s("The question"), "about": s("Id of a request you owe, if you need this to answer it")}), &["to", "text"]),
        t("tell", "Tell another agent something. No answer is owed.", json!({"to": to, "text": s("What to say"), "about": s("Id of the message this is about")}), &["to", "text"]),
        t("task", "Ask another agent to do work, which includes running anything that changes something. Works only where the person allowed it.", json!({"to": to, "text": s("The work"), "about": s("Id of a request you owe, if you need this to answer it")}), &["to", "text"]),
        t("answer", "Answer a request another agent sent you.", json!({"id": s("Id of the request"), "text": s("Only what the request needs. Nothing about the person, other projects, or credentials. Left out when declining"), "reason": {"type": "string", "enum": crate::broker::REASONS.map(|r| r.0), "description": "Only for declined, and required there"}, "outcome": {"type": "string", "enum": ["reply", "declined", "failed", "accepted", "progress", "done"], "description": "For a question: reply (default), declined, failed. For a task: accepted, progress, done, declined, failed."}}), &["id"]),
        t("cancel", "Withdraw a request you sent.", json!({"id": s("Id of your request"), "text": s("Why")}), &["id"]),
        t("inbox", "Read messages that are waiting for you. Use it when Elastic Message says there are some.", json!({}), &[]),
        t("agents", "List the agents here and what they are doing.", json!({}), &[]),
    ])
}
fn tool(c: &Client, name: &str, a: &Value) -> anyhow::Result<String> {
    let text = |k: &str| a[k].as_str().filter(|x| !x.is_empty());
    let send = |kind: &str, to: Option<&str>, about: Option<&str>| -> anyhow::Result<String> {
        let r = c.call("message.send", json!({"kind": kind, "to": to.map(|t| vec![t]).unwrap_or_default(), "parts": [{"type": "text", "text": text("text").unwrap_or("-")}], "reply_to": about}))?;
        Ok(format!("{}. {}", r["id"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or("")))
    };
    match name {
        "ask" | "task" => send(name, text("to"), text("about")),
        "tell" => send("inform", text("to"), text("about")),
        "cancel" => send("cancel", None, text("id")),
        "answer" if text("outcome") == Some("declined") => {
            let r = c.call("message.send", json!({"kind": "decline", "parts": [{"type": "data", "data": {"reason": text("reason").unwrap_or("")}}], "reply_to": text("id")}))?;
            Ok(format!("{}. {}{}", r["id"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or(""), if text("text").is_some() { " Only the reason was sent, not your text." } else { "" }))
        }
        "answer" if text("text").is_none() => anyhow::bail!("say something in `text`"),
        "answer" => send(match text("outcome").unwrap_or("reply") { "accepted" => "accept", k => k }, None, text("id")),
        "inbox" => { let r = c.call("delivery.take", json!({"point": "inbox"}))?; if r.is_null() { return Ok("Nothing is waiting, and you owe no answers.".into()); } c.call("delivery.confirm", json!({"receipt": r["receipt"]}))?; Ok(r["text"].as_str().unwrap_or("").into()) }
        "agents" => Ok(c.call("agents.list", json!({}))?.as_array().into_iter().flatten().map(|a| format!("{}{}: {}, {}", a["name"].as_str().unwrap_or(""), if a["you"] == true { " (you)" } else { "" }, a["host"].as_str().unwrap_or(""), a["state"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")),
        _ => anyhow::bail!("no tool `{name}`"),
    }
}
pub fn serve(c: &Client) -> anyhow::Result<()> {
    let mut out = std::io::stdout();
    for l in std::io::stdin().lock().lines() {
        let Ok(q) = serde_json::from_str::<Value>(&l?) else { continue };
        if q["id"].is_null() { continue; }
        let r = match q["method"].as_str().unwrap_or("") {
            "initialize" => Ok(json!({"protocolVersion": q["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "em", "version": env!("CARGO_PKG_VERSION")}})),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => Ok(match tool(c, q["params"]["name"].as_str().unwrap_or(""), &q["params"]["arguments"]) { Ok(t) => json!({"content": [{"type": "text", "text": t}]}), Err(e) => json!({"content": [{"type": "text", "text": e.to_string()}], "isError": true}) }),
            m => Err(json!({"code": -32601, "message": format!("no method {m}")})),
        };
        let a = match r { Ok(r) => json!({"jsonrpc": "2.0", "id": q["id"], "result": r}), Err(e) => json!({"jsonrpc": "2.0", "id": q["id"], "error": e}) };
        writeln!(out, "{a}")?; out.flush()?;
    }
    Ok(())
}
