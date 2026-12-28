//! Claude Code: hooks and tools passed for this launch only. No configuration file is written.
use em_client::{Client, adapter::{Adapter, Launch, Start}, taken::{IN_TIME, word}};
use serde_json::{Value, json};
use std::{io::{Read, Write}, process::Command, time::Duration};

/// Of longer hook text the model sees a preview only. The host counts as JavaScript does; its page says "capped at
/// 10,000 characters", which leaves open what happens at exactly that many, so that many are not sent.
const HOOK: usize = 10_000;
/// A tool result is moved to a file above 25,000 tokens or 50,000 characters. A token is at least one byte.
const PAGE: &str = "24000";
const TOO_LONG: &str = "Elastic Message: messages from other agents are waiting that are too long to be shown here. Read them with the em tool `inbox`.";

pub struct Claude;
impl Adapter for Claude {
    fn name(&self) -> &'static str { "claude" }
    fn title(&self) -> &'static str { "Claude Code" }
    fn new_reference(&self) -> Option<String> { Some(uuid()) }
    fn accepts(&self, args: &[String]) -> anyhow::Result<()> { accepts(args) }
    fn start(&self, _: &Client, l: &Launch) -> anyhow::Result<Start> { Ok(Start { command: command(l)?, beside: None }) }
    fn hook(&self, c: &Client, event: &str) -> i32 { hook(c, event) }
}

/// What `em` sets itself cannot come from the person's own options.
fn accepts(args: &[String]) -> anyhow::Result<()> {
    if args.iter().any(|a| a.starts_with("--settings") || a == "--session-id" || a == "--resume" || a == "-r" || a == "--continue" || a == "-c") { anyhow::bail!("`em` sets --settings and the session itself; use `em run claude --resume` to continue"); }
    Ok(())
}
fn command(l: &Launch) -> anyhow::Result<Command> {
    let (args, resume, notice) = (l.args, l.resume, l.notice); let Some(reference) = l.reference else { anyhow::bail!("Claude Code needs the id of its conversation") };
    let ours = l.back.hook.iter().map(|w| word(w)).collect::<Vec<_>>().join(" "); let Some((tools, with)) = l.back.tools.split_first() else { anyhow::bail!("no command for the tools") }; let with = [with, &["--page".into(), PAGE.into()]].concat();
    let hook = |event: &str, more: Value| { let mut k = json!({"type": "command", "command": format!("{ours} {event}")}); k.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); json!({"hooks": [k]}) };
    let quick = || json!({"timeout": 10});
    let waiter = || hook("wait", json!({"asyncRewake": true, "timeout": 86400}));
    let settings = json!({"permissions": {"allow": ["mcp__em", format!("Bash({} {IN_TIME}:*)", word(tools))]}, "hooks": {
        "SessionStart": [hook("start", quick()), waiter()], "UserPromptSubmit": [hook("prompt", quick())],
        "PermissionRequest": [hook("permission", quick())], "PostToolUse": [hook("tool", quick())], "Stop": [hook("stop", quick()), waiter()] }});
    let mut k = Command::new("claude");
    // Otherwise the host shows only the names of our tools, and an agent spends turns on searching for them. This holds for this session only.
    k.args([if resume { "--resume" } else { "--session-id" }, reference, "--settings", &settings.to_string(), "--mcp-config", &json!({"mcpServers": {"em": {"command": tools, "args": with, "alwaysLoad": true}}}).to_string(), "--append-system-prompt", notice]).args(args);
    Ok(k)
}

/// Runs inside the person's session. Any trouble here is silent: a message bus must not break someone's work.
fn hook(c: &Client, event: &str) -> i32 {
    let mut s = String::new(); let _ = std::io::stdin().read_to_string(&mut s);
    let i: Value = serde_json::from_str(&s).unwrap_or_default();
    if !i["agent_id"].is_null() { return 0; } // a subagent's tools; messages go to the main conversation
    let quick = |m: &str, p: Value| c.call_in(m, p, Duration::from_millis(500));
    let limit = Duration::from_millis(500);
    let say = |v: Value| { let mut out = std::io::stdout(); writeln!(out, "{v}").and_then(|_| out.flush()).is_ok() };
    let hand = |point: &str, wrap: &dyn Fn(&str) -> Value| {
        // Taking more would claim the same message again. While the agent works it has been told once; before it rests, once more.
        match c.held(limit) {
            Err(_) => return,
            Ok(Some(_)) if point == "working" => return,
            Ok(Some(mut h)) if !h.reminded => { h.reminded = true; if h.save().is_ok() { say(wrap(TOO_LONG)); } return }
            Ok(Some(h)) => h.drop(),
            Ok(None) => {}
        }
        let Ok(Some(taken)) = c.take(point, limit) else { return }; let t = &taken.text();
        // Unconfirmed until the agent has read it. If it cannot be kept, it is given again when the claim runs out.
        if t.encode_utf16().count() >= HOOK { if c.hold(&taken, point != "working", limit).is_ok() { say(wrap(TOO_LONG)); } return }
        if say(wrap(t)) { let _ = c.confirm(&taken.receipt(), limit); }
    };
    match event {
        "start" => {
            // `/clear` and `/resume` change the conversation inside the running program. Compaction keeps its id.
            if let Some(r) = i["session_id"].as_str() { let _ = quick("session.ref", json!({"ref": r})); }
            // Whoever was in the middle of a long text no longer has its beginning.
            if let Ok(Some(mut h)) = c.held(limit) { h.read = 0; h.reminded = false; let _ = h.save(); }
            if i["source"] == "compact" { c.brief_again(); } else { let _ = quick("session.state", json!({"state": "idle"})); }
        }
        "prompt" => {
            let _ = quick("session.state", json!({"state": "working"}));
            if c.brief_changed() { hand("working", &|t| json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": t}})); }
        }
        // Only noted, so that the person can see who waits for them. No output means no decision: the prompt stays theirs.
        "permission" => { let _ = quick("session.state", json!({"state": "blocked"})); }
        "tool" => hand("working", &|t| json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": t}})),
        "stop" => hand("turn_end", &|t| json!({"decision": "block", "reason": t})),
        // Wakes the session with a signal only. The host shows this as its own notice, so no peer's words may be in it.
        // The person's own words may.
        "wait" => match c.wait(true).as_deref() {
            Some("brief") => { if let Some((t, r)) = c.brief_now(limit) { eprintln!("{t}"); c.brief_shown(&r); return 2; } }
            Some(_) => { eprintln!("Elastic Message: messages from other agents are waiting. Read them with the em tool `inbox`."); return 2; }
            None => {}
        },
        _ => {}
    }
    0
}
fn uuid() -> String {
    use std::io::Read; let mut b = [0u8; 16]; std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("random bytes");
    b[6] = b[6] & 15 | 64; b[8] = b[8] & 63 | 128; let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}
