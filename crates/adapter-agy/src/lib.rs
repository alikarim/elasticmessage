//! Antigravity CLI (`agy`): an ephemeral plugin passed with `--add-dir` for this launch only. No file of the host or project is changed.
use em_client::{Client, adapter::{Adapter, Launch, Start}, private_dir, private_file};
use serde_json::{Value, json};
use std::{io::{Read, Write}, os::fd::AsRawFd, path::{Path, PathBuf}, process::Command, time::Duration};

/// Conservative cap for hook-injected text; longer messages are held and read via `inbox`.
const HOOK: usize = 10_000;
/// Kept safely under common tool-result truncation limits.
const PAGE: &str = "24000";
const TOO_LONG: &str = "Elastic Message: messages from other agents are waiting that are too long to be shown here. Read them with the em tool `inbox`.";

pub struct Agy;
impl Adapter for Agy {
    fn name(&self) -> &'static str { "agy" }
    fn title(&self) -> &'static str { "Antigravity" }
    fn start(&self, c: &Client, l: &Launch) -> anyhow::Result<Start> { start(c, l) }
    fn hook(&self, c: &Client, event: &str) -> i32 { hook(c, event) }
}

struct PluginDir(PathBuf);
impl Drop for PluginDir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// For a shell. Paths with quotes are refused before they come here.
fn word(w: &str) -> String {
    if !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b':')) {
        w.into()
    } else {
        format!("'{w}'")
    }
}

fn start(c: &Client, l: &Launch) -> anyhow::Result<Start> {
    let args = l.args;
    if args.iter().any(|a| a.starts_with("--settings") || matches!(a.as_str(), "--resume" | "-r" | "--conversation" | "--continue" | "-c" | "--server" | "--remote-agent")) {
        anyhow::bail!("`em` sets --settings, --no-server and the conversation itself; use `em run agy --resume` to continue");
    }
    let ours = l.back.hook.iter().map(|w| word(w)).collect::<Vec<_>>().join(" ");
    let Some((tools, with)) = l.back.tools.split_first() else { anyhow::bail!("no command for the tools") };
    let with = [with, &["--page".into(), PAGE.into()]].concat();
    let non_interactive = args.iter().any(|a| matches!(a.as_str(), "-p" | "--print" | "--prompt") || a.starts_with("--print=") || a.starts_with("--prompt=") || a.starts_with("-p="));

    let pid = std::process::id();
    let run = c.home.join("run"); private_dir(&run)?;
    let dir = run.join(format!("agy-{pid}"));
    let _ = std::fs::remove_dir_all(&dir);
    let agents = dir.join(".agents");
    let plugins = agents.join("plugins");
    let plugin = plugins.join("em");
    let rules = plugin.join("rules");
    for d in [&dir, &agents, &plugins, &plugin, &rules] { private_dir(d)?; }

    let wait_cmd = format!("{ours} wait:{pid}");
    private_file(&dir.join("wait.cmd"), false)?.write_all(wait_cmd.as_bytes())?;

    let hook = |event: String| json!({"type": "command", "command": format!("{ours} {event}"), "timeout": 10});
    private_file(&plugin.join("plugin.json"), false)?.write_all(json!({"name": "em", "version": env!("CARGO_PKG_VERSION")}).to_string().as_bytes())?;
    private_file(&plugin.join("hooks.json"), false)?.write_all(json!({"em": {
        "SessionStart": [hook(format!("start:{pid}"))],
        "PreInvocation": [hook(format!("pre-invocation:{pid}"))],
        "Stop": [hook(if non_interactive { "stop".into() } else { format!("stop:{pid}") })],
    }}).to_string().as_bytes())?;
    private_file(&plugin.join("mcp_config.json"), false)?.write_all(json!({"mcpServers": {"em": {"command": tools, "args": with}}}).to_string().as_bytes())?;
    private_file(&rules.join("AGENTS.md"), false)?.write_all(format!("{}\n", l.notice).as_bytes())?;

    // Antigravity namespaces a plugin's MCP servers as `<plugin>_<server>`, so plugin `em` + server `em` is `em_em`.
    // In interactive mode, also allow the exact background waiter command so `agy` can wake up while idle without prompting.
    let mut allow = vec!["mcp(em_em/*)".to_string()];
    if !non_interactive { allow.push(format!("command({wait_cmd})")); }

    let mut k = Command::new("agy");
    // `--no-server` keeps the language server, hooks and MCP server inside this process tree so the broker identifies this agent and everything ends with `em run`.
    k.args(["--no-server", "--add-dir"]).arg(&dir).args(["--settings", &json!({"permissions": {"allow": allow}}).to_string()]);
    if let Some(r) = l.reference.filter(|_| l.resume) { k.args(["--resume", r]); }
    k.args(args);
    Ok(Start { command: k, beside: Some(Box::new(PluginDir(dir))) })
}

/// True while a background `wait` process holds a shared lock on `wait.lock`.
fn waiter_alive(dir: &Path) -> bool {
    let Ok(f) = std::fs::File::open(dir.join("wait.lock")) else { return false };
    unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) != 0 }
}

/// Runs inside the person's session. Any trouble here is silent: a message bus must not break someone's work.
fn hook(c: &Client, event: &str) -> i32 {
    let (kind, pid) = match event.split_once(':') { Some((k, p)) => (k, Some(p)), None => (event, None) };
    let dir = pid.map(|p| c.home.join("run").join(format!("agy-{p}")));

    // Wakes an idle session via background task completion, carrying a signal only (no peer words).
    if kind == "wait" {
        let _lock = dir.as_ref().and_then(|d| private_file(&d.join("wait.lock"), true).ok()).inspect(|f| {
            unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_SH); }
        });
        if c.wait(true).is_some() {
            println!("Elastic Message: messages from other agents are waiting. Check any injected <peer_message> blocks or call the em tool `inbox`, handle them, and answer with the em tool `answer`.");
        }
        return 0;
    }

    let mut s = String::new(); let _ = std::io::stdin().read_to_string(&mut s);
    let i: Value = serde_json::from_str(&s).unwrap_or_default();
    // Subagents carry their own conversationId different from rootConversationId; messages go to the main conversation.
    if let (Some(cid), Some(rid)) = (i["conversationId"].as_str(), i["rootConversationId"].as_str())
        && !rid.is_empty() && cid != rid { return 0; }
    let limit = Duration::from_millis(500);
    let quick = |m: &str, p: Value| c.call_in(m, p, limit);
    let say = |v: Value| { let mut out = std::io::stdout(); writeln!(out, "{v}").and_then(|_| out.flush()).is_ok() };
    let update_ref = || {
        if let Some(r) = i["conversationId"].as_str().filter(|s| !s.is_empty()) { let _ = quick("session.ref", json!({"ref": r})); }
    };
    let hand = |point: &str, wrap: &dyn Fn(&str) -> Value| -> bool {
        match c.held(limit) {
            Err(_) => return false,
            Ok(Some(_)) if point == "working" => return false,
            Ok(Some(mut h)) if !h.reminded => { h.reminded = true; return h.save().is_ok() && say(wrap(TOO_LONG)); }
            Ok(Some(h)) => h.drop(),
            Ok(None) => {}
        }
        let Ok(r) = quick("delivery.take", json!({"point": point})) else { return false };
        let Some(t) = r["text"].as_str() else { return false };
        if t.encode_utf16().count() >= HOOK {
            return c.hold(t, &r["receipt"], point != "working", limit).is_ok() && say(wrap(TOO_LONG));
        }
        if say(wrap(t)) { let _ = quick("delivery.confirm", json!({"receipt": r["receipt"]})); return true; }
        false
    };
    match kind {
        "start" => {
            update_ref();
            if let Ok(Some(mut h)) = c.held(limit) { h.read = 0; h.reminded = false; let _ = h.save(); }
            let _ = quick("session.state", json!({"state": "idle"}));
            say(json!({}));
        }
        "pre-invocation" => {
            update_ref();
            if i["invocationNum"].as_u64() == Some(0) {
                if let Some(d) = &dir { let _ = std::fs::remove_file(d.join("wait-asked")); }
                let _ = quick("session.state", json!({"state": "working"}));
            }
            if !hand("working", &|t| json!({"injectSteps": [{"systemMessage": {"systemMessage": t}}]})) { say(json!({})); }
        }
        "stop" => {
            // The person cancelled the turn: stay quiet until they start the next one.
            if i["terminationReason"].as_str() == Some("USER_CANCELED") {
                let _ = quick("session.state", json!({"state": "blocked"}));
                say(json!({}));
                return 0;
            }
            if hand("turn_end", &|t| json!({"decision": "continue", "reason": t})) { return 0; }
            // Nothing is pending and the broker has set state to idle. Ensure a background waiter is running so incoming messages wake this session while idle.
            if let Some(d) = &dir
                && d.is_dir()
                && !waiter_alive(d)
                && !d.join("wait-asked").exists()
                && let Ok(wait_cmd) = std::fs::read_to_string(d.join("wait.cmd"))
            {
                let _ = private_file(&d.join("wait-asked"), false);
                say(json!({
                    "decision": "continue",
                    "reason": format!("Start the Elastic Message background waiter now using run_command with CommandLine=\"{wait_cmd}\", WaitMsBeforeAsync=500, IsDaemon=false. Do not wait for it; as soon as it is running in the background, end your turn with no further tool calls or commentary.")
                }));
                return 0;
            }
            say(json!({}));
        }
        _ => {}
    }
    0
}
