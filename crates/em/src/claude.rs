//! Claude Code: hooks and tools passed for this launch only. No configuration file is written.
use crate::client::{Client, exe};
use serde_json::{Value, json};
use std::{io::{Read, Write}, process::Command, time::Duration};

pub fn command(c: &Client, reference: &str, resume: bool, notice: &str, args: &[String]) -> anyhow::Result<Command> {
    if args.iter().any(|a| a.starts_with("--settings") || a == "--session-id" || a == "--resume" || a == "-r" || a == "--continue" || a == "-c") { anyhow::bail!("`em` sets --settings and the session itself; use `em run claude --resume` to continue"); }
    let (e, h) = exe(&c.home)?;
    let hook = |event: &str, more: Value| { let mut k = json!({"type": "command", "command": format!("'{e}' --home '{h}' hook claude {event}")}); k.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); json!({"hooks": [k]}) };
    let quick = || json!({"timeout": 10});
    let waiter = || hook("wait", json!({"asyncRewake": true, "timeout": 86400}));
    let settings = json!({"permissions": {"allow": ["mcp__em"]}, "hooks": {
        "SessionStart": [hook("start", quick()), waiter()], "UserPromptSubmit": [hook("prompt", quick())],
        "PermissionRequest": [hook("permission", quick())], "PostToolUse": [hook("tool", quick())], "Stop": [hook("stop", quick()), waiter()] }});
    let mut k = Command::new("claude");
    k.args([if resume { "--resume" } else { "--session-id" }, reference, "--settings", &settings.to_string(), "--mcp-config", &json!({"mcpServers": {"em": {"command": e, "args": ["--home", h, "mcp"]}}}).to_string(), "--append-system-prompt", notice]).args(args);
    Ok(k)
}

/// Runs inside the person's session. Any trouble here is silent: a message bus must not break someone's work.
pub fn hook(c: &Client, event: &str) -> i32 {
    let mut s = String::new(); let _ = std::io::stdin().read_to_string(&mut s);
    let i: Value = serde_json::from_str(&s).unwrap_or_default();
    if !i["agent_id"].is_null() { return 0; } // a subagent's tools; messages go to the main conversation
    let quick = |m: &str, p: Value| c.call_in(m, p, Duration::from_millis(500));
    let hand = |point: &str, wrap: &dyn Fn(&str) -> Value| {
        let Ok(r) = quick("delivery.take", json!({"point": point})) else { return };
        let Some(t) = r["text"].as_str() else { return };
        let mut out = std::io::stdout();
        if writeln!(out, "{}", wrap(t)).and_then(|_| out.flush()).is_ok() { let _ = quick("delivery.confirm", json!({"receipt": r["receipt"]})); }
    };
    match event {
        "start" => {
            // `/clear` and `/resume` change the conversation inside the running program. Compaction keeps its id.
            if let Some(r) = i["session_id"].as_str() { let _ = quick("session.ref", json!({"ref": r})); }
            if i["source"] != "compact" { let _ = quick("session.state", json!({"state": "idle"})); }
        }
        "prompt" => { let _ = quick("session.state", json!({"state": "working"})); }
        // Only noted, so that the person can see who waits for them. No output means no decision: the prompt stays theirs.
        "permission" => { let _ = quick("session.state", json!({"state": "blocked"})); }
        "tool" => hand("working", &|t| json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": t}})),
        "stop" => hand("turn_end", &|t| json!({"decision": "block", "reason": t})),
        // Wakes the session with a signal only. The host shows this as its own notice, so no peer's words may be in it.
        "wait" => if c.wait(true).is_some() {
            eprintln!("Elastic Message: messages from other agents are waiting. Read them with the em tool `inbox`."); return 2;
        },
        _ => {}
    }
    0
}
