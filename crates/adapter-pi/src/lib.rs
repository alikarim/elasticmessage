//! Pi: an ephemeral extension passed with `--extension` for this launch only. No file of the host or project is changed.
use em_client::{Client, adapter::{Adapter, Launch, Start}, private_dir, private_file};
use serde_json::{Value, json};
use std::{io::{Read, Write}, path::PathBuf, process::Command, time::Duration};

/// Pi truncates MCP tool text results above 20 KB.
const PAGE: &str = "19000";

pub struct Pi;
impl Adapter for Pi {
    fn name(&self) -> &'static str { "pi" }
    fn title(&self) -> &'static str { "Pi" }
    fn new_reference(&self) -> Option<String> { Some(uuid()) }
    fn accepts(&self, args: &[String]) -> anyhow::Result<()> { accepts(args) }
    fn start(&self, c: &Client, l: &Launch) -> anyhow::Result<Start> { start(c, l) }
    fn hook(&self, c: &Client, event: &str) -> i32 { hook(c, event) }
}

struct TempExt(PathBuf);
impl Drop for TempExt { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

fn extension_source(tools: &[String], hook: &[String]) -> String {
    include_str!("extension.mjs").replacen("__TOOLS__", &json!(tools).to_string(), 1).replacen("__HOOK__", &json!(hook).to_string(), 1)
}

/// What `em` sets itself cannot come from the person's own options.
fn accepts(args: &[String]) -> anyhow::Result<()> {
    if args.iter().any(|a| a.starts_with("--session") || matches!(a.as_str(), "--resume" | "-r" | "--continue" | "-c" | "--fork" | "--no-session" | "--no-mcp")) {
        anyhow::bail!("`em` sets the session and MCP tools itself; use `em run pi --resume` to continue");
    }
    Ok(())
}
fn start(c: &Client, l: &Launch) -> anyhow::Result<Start> {
    let Some(reference) = l.reference else { anyhow::bail!("Pi needs the id of its conversation") };
    if l.back.tools.is_empty() || l.back.hook.is_empty() { anyhow::bail!("no command for the tools or hooks"); }
    let tools = [l.back.tools.as_slice(), &["--page".into(), PAGE.into()]].concat();
    let run = c.home.join("run"); private_dir(&run)?;
    let ext = run.join(format!("pi-{}.mjs", std::process::id()));
    private_file(&ext, false)?.write_all(extension_source(&tools, &l.back.hook).as_bytes())?;

    let mut k = Command::new("pi");
    k.args([if l.resume { "--session" } else { "--session-id" }, reference, "--extension"]).arg(&ext).args(["--append-system-prompt", l.notice]).args(l.args);
    Ok(Start { command: k, beside: Some(Box::new(TempExt(ext))) })
}

/// Runs inside the person's session. Any trouble here is silent: a message bus must not break someone's work.
fn hook(c: &Client, event: &str) -> i32 {
    let mut s = String::new(); let _ = std::io::stdin().read_to_string(&mut s);
    let i: Value = serde_json::from_str(&s).unwrap_or_default();
    let limit = Duration::from_millis(500);
    let quick = |m: &str, p: Value| c.call_in(m, p, limit);
    let say = |v: Value| { let mut out = std::io::stdout(); let _ = writeln!(out, "{v}").and_then(|_| out.flush()); };
    match event {
        "start" => {
            if let Some(r) = i["sessionId"].as_str().filter(|s| !s.is_empty()) { let _ = quick("session.ref", json!({"ref": r})); }
            if i["reason"] != "reload"
                && let Ok(Some(mut h)) = c.held(limit) { h.read = 0; h.reminded = false; let _ = h.save(); }
            if i["idle"] == true { let _ = quick("session.state", json!({"state": "idle"})); }
        }
        "compact" => {
            c.brief_again();
            if let Ok(Some(mut h)) = c.held(limit) { h.read = 0; h.reminded = false; let _ = h.save(); }
        }
        "working" => { let _ = quick("session.state", json!({"state": "working"})); }
        "idle" => { let _ = quick("session.state", json!({"state": "idle"})); }
        "blocked" | "interrupted" => { let _ = quick("session.state", json!({"state": "blocked"})); }
        "unblocked" => {
            if i["interrupted"] != true {
                let _ = quick("session.state", json!({"state": if i["idle"] == true { "idle" } else { "working" }}));
            }
        }
        "take" => {
            let point = i["point"].as_str().unwrap_or("");
            if !point.is_empty()
                && let Ok(Some(t)) = c.take(point, limit) { say(json!({"text": t.text(), "receipt": t.receipt()})); }
        }
        "confirm" => {
            c.given(&i["receipt"], limit);
            let _ = c.confirm(&i["receipt"], limit);
        }
        "wait" => match c.wait(true) {
            Some(point) => println!("{}", if point == "brief" { "idle" } else { &point }),
            None => return 1,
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
