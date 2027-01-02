//! The agents' side: MCP tools over stdio. The host starts this outside its command sandbox, so no sandbox is opened for us.
use em_client::{Client, held::Held, taken::{Taken, check, passed}};
use serde_json::{Value, json};
pub mod through;
use std::{collections::{HashMap, VecDeque}, io::{BufRead, Write}, sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, sync_channel}, time::{Duration, Instant}};

/// The host name of a session whose program is reached by its tool calls only. Nothing can be put in front of it.
pub const PLAIN: &str = "mcp";
/// The longest wait of one `inbox`, in seconds. Many hosts give a tool a minute.
const LONGEST: u64 = 45;
/// The page for a host that nobody has looked at: a little less than the smallest limit that is known.
pub const PAGE: usize = 19_000;
/// For a program that has to look for its messages itself.
fn plain_tools() -> Value {
    let mut l = tools();
    for t in l.as_array_mut().into_iter().flatten() { match t["name"].as_str() {
        Some("ask") => t["description"] = json!("Ask another agent a question that it can answer without changing anything; for anything else use `task`. The answer is not brought to you: call `inbox` later, with `wait_s` if you have nothing else to do."),
        Some("inbox") => { t["description"] = json!("Read messages that are waiting for you, and what you still owe. Nothing is brought to you, so call it after you have asked something, and before you finish."); t["inputSchema"]["properties"] = json!({"wait_s": {"type": "integer", "minimum": 1, "maximum": LONGEST, "description": "If nothing is there, wait up to so many seconds for a message"}}); }
        _ => {}
    } }
    l
}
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
enum After {
    Confirm(Taken),
    Part(Held, usize),
}
impl After {
    fn run(self, c: &Client) {
        match self {
            After::Confirm(t) => {
                if c.confirm(&t.receipt(), Duration::from_secs(5)).is_err() {
                    eprintln!("em: delivery confirmation failed; the message may be shown again");
                }
            }
            After::Part(mut h, end) => {
                h.read = end;
                h.reminded = false;
                if h.save().is_err() || h.confirm(c).is_err() {
                    eprintln!(
                        "em: could not record delivery progress; this page may be shown again"
                    );
                } else if end == h.text.len() {
                    h.drop();
                }
            }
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
fn supervised(c: &Client) -> bool {
    c.broker.is_empty()
        && std::env::var_os("EM_REMOTE_BRIDGE").as_deref() == Some(c.home.as_os_str())
}
/// With a start limit, the permission comes with a check for the command that does the work. Agents like to read first, and then put it only there.
/// Whoever asks again gets the same permission: only the first `accept` of an attempt has one (S2).
fn accept(
    c: &Client,
    id: Option<&str>,
    attempt: &Value,
    mine: &mut HashMap<String, String>,
) -> anyhow::Result<String> {
    let own = mine
        .entry(json!([id, attempt.as_u64().unwrap_or(1)]).to_string())
        .or_insert_with(|| em_protocol::new_id("msg_"));
    let asked = passed();
    let mut draft = json!({"attempt": attempt, "kind": "accept", "to": [], "parts": [{"type": "text", "text": "Accepted."}], "reply_to": id});
    if !supervised(c) {
        draft["id"] = json!(own);
    }
    let r = c.call("message.send", draft)?;
    if supervised(c) {
        let action = r["remote_begin"]
            .as_str()
            .filter(|s| em_protocol::id_ok(s, "op_"))
            .ok_or_else(|| anyhow::anyhow!("no remote start permission"))?;
        let exe = std::env::current_exe()?;
        let word = |s: &std::path::Path| {
            s.to_str()
                .filter(|s| !s.contains('\''))
                .map(em_client::taken::word)
                .ok_or_else(|| anyhow::anyhow!("invalid start path"))
        };
        return Ok(format!(
            "Before beginning, run this check once in front of the command that starts the work: `{} --remote-bridge {} begin {} && `. If the check fails, stop. Do not repeat the work. For target deduplication use the original request ID.",
            word(&exe)?,
            word(&c.home)?,
            action
        ));
    }
    let mut t = format!(
        "{}. {}",
        r["id"].as_str().unwrap_or(""),
        r["note"].as_str().unwrap_or("")
    );
    if let (Some(left @ 1..), Some(program)) = (
        r["left_ms"].as_u64(),
        std::env::current_exe()
            .ok()
            .and_then(|e| e.to_str().map(String::from)),
    ) {
        t += &format!(
            "\nThe person who runs you wants this: if a shell command does the work, put this check in front of that very command, on the same line, and do not run it without the check: `{} && `. Reading or looking first needs no check and does not replace it. It lets one command begin the work, and none after the time is over, for example if it was held up at a prompt.",
            check(
                &program,
                asked,
                Duration::from_millis(left),
                &format!("{}-{}", id.unwrap_or(""), attempt.as_u64().unwrap_or(1))
            )
        );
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
            let mut finding = json!({"id": text("id"), "attempt": a["attempt"], "found": text("outcome"), "note": text("text")});
            if !supervised(c) { finding["key"] = json!(key); }
            c.call("request.checked", finding)?; mine.remove(&once); Ok("Noted. The person decides now; do not begin it.".into()) }
        "answer" if text("text").is_none() => anyhow::bail!("say something in `text`"),
        "answer" => send(text("outcome").unwrap_or("reply"), vec![], text("id")),
        "agents" => Ok(c.call("participants.list", json!({}))?.as_array().into_iter().flatten().map(|a| format!("{}{}: {}, {}", a["name"].as_str().unwrap_or(""), if a["you"] == true { " (you)" } else { "" }, a["host"].as_str().unwrap_or(""), a["state"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")),
        _ => anyhow::bail!("no tool `{name}`. Use tools/list to see the available tools"),
    }
}
/// The lines that a host, or the bridge, sends.
pub fn lines(r: impl BufRead + Send + 'static) -> Receiver<Value> {
    let (tx, rx) = sync_channel(32);
    std::thread::spawn(move || {
        for l in em_client::bounded_lines(r, 1024 * 1024, true) {
            let Ok(l) = l else { break };
            if let Ok(q) = serde_json::from_str::<Value>(&l)
                && tx.send(q).is_err()
            {
                break;
            }
        }
    });
    rx
}
/// The answers that need nobody else. None: a call of a tool, or nothing to answer.
fn simple(q: &Value, plain: bool, told: impl Fn() -> Option<String>) -> Option<Value> {
    let r = match q["method"].as_str().unwrap_or("") {
        _ if q["id"].is_null() => return None,
        "tools/call" => return None,
        "initialize" => { let mut r = json!({"protocolVersion": q["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "em", "version": env!("CARGO_PKG_VERSION")}}); if let Some(t) = told() { r["instructions"] = json!(t); } Ok(r) }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": if plain { plain_tools() } else { tools() }})),
        m => Err(json!({"code": -32601, "message": format!("no method {m}")})),
    };
    Some(match r { Ok(r) => json!({"jsonrpc": "2.0", "id": q["id"], "result": r}), Err(e) => json!({"jsonrpc": "2.0", "id": q["id"], "error": e}) })
}
fn result(id: &Value, r: Result<String, String>) -> Value {
    let (t, bad) = match r { Ok(t) => (t, false), Err(t) => (t, true) }; let mut v = json!({"content": [{"type": "text", "text": t}]}); if bad { v["isError"] = json!(true); } json!({"jsonrpc": "2.0", "id": id, "result": v})
}
/// What the program is told, as the person can read it.
fn told(c: &Client, name: &str) -> Option<String> { std::fs::read_to_string(c.home.join("run").join(format!("{name}.txt"))).ok().map(|t| t.trim_end().into()) }

/// One conversation with a program that calls the tools.
pub struct Server<'a> {
    pub client: &'a Client,
    /// The longest result, in bytes of JSON, that the host shows whole.
    pub page: usize,
    /// Nothing can be put in front of this program, so it has to look.
    pub plain: bool,
    pub from: Receiver<Value>,
    /// Between us and the host is another process. What it was given counts as shown only when it says so.
    pub shown: bool,
}
const MAX_PENDING_TASKS: usize = 64;
const RETRY_WINDOW: Duration = Duration::from_secs(35);
const RETRY_DELAYS: [u64; 6] = [1, 2, 4, 8, 8, 8];

// Only explicit broker refusals can enter this queue. Each request keeps its
// own budget, cancellation id and original error for disconnect or expiry.
struct Retry {
    call: Value,
    wake: Instant,
    deadline: Instant,
    step: usize,
    error: String,
}

impl Server<'_> {
    /// `may`: asked before each call; an error is told to the program, and nothing is done.
    pub fn run(self, out: &mut dyn Write, may: &mut dyn FnMut() -> Result<(), String>) -> anyhow::Result<()> {
        let (mut mine, mut later, mut begun) = (HashMap::new(), VecDeque::new(), !self.plain);
        let fresh = |q| (q, 0, Instant::now() + RETRY_WINDOW);
        let mut pending: Vec<Retry> = Vec::new();
        loop {
            // Bound the wait even when a steady stream of input prevents a timeout.
            if let Some(i) = pending.iter().position(|r| Instant::now() >= r.deadline) {
                let expired = pending.remove(i);
                writeln!(out, "{}", result(&expired.call["id"], Err(expired.error)))?;
                out.flush()?;
                continue;
            }
            let (q, step, deadline) = if let Some(q) = later.pop_front() {
                fresh(q)
            } else if let Some((i, next)) = pending.iter().enumerate().min_by_key(|(_, r)| r.wake) {
                match self.from.recv_timeout(next.wake.saturating_duration_since(Instant::now())) {
                    Ok(q) => fresh(q),
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        if Instant::now() >= next.deadline { continue; }
                        let r = pending.remove(i);
                        (r.call, r.step, r.deadline)
                    }
                }
            } else {
                let Ok(q) = self.from.recv() else { break };
                fresh(q)
            };
            if q["method"] == "notifications/cancelled" {
                pending.retain(|r| r.call["id"] != q["params"]["requestId"]);
                continue;
            }
            let me = || self.plain.then(|| you(self.client)).flatten().and_then(|n| told(self.client, &n.0));
            if let Some(a) = simple(&q, self.plain, me) { writeln!(out, "{a}")?; out.flush()?; continue; }
            if q["id"].is_null() || q["method"] != "tools/call" { continue; }
            let (name, args) = (q["params"]["name"].as_str().unwrap_or(""), &q["params"]["arguments"]); let mut after = None;
            let allowed = may();
            // No hook says so for this program, and before that the broker does not say what waits.
            if allowed.is_ok() && !begun { begun = self.client.call("session.state", json!({"state": "working"})).is_ok(); }
            let r = match allowed {
                Err(e) => Err(e),
                Ok(()) if name == "inbox" => { match self.inbox(&q, &mut later, out, pending.is_empty())? { None => continue, Some(r) => r.map(|(t, a)| { after = a; t }).map_err(|e| e.to_string()) } }
                Ok(()) => {
                    let result = tool(self.client, name, args, &mut mine);
                    if name == "task" && pending.len() < MAX_PENDING_TASKS
                        && ["about", "deliver_within_s", "start_within_s", "expires_in_s"].iter().all(|k| args[*k].is_null())
                        && let Err(e) = &result && e.is::<em_client::RateLimited>()
                        && let Some(&seconds) = RETRY_DELAYS.get(step)
                    {
                        let wake = Instant::now() + Duration::from_secs(seconds);
                        if wake <= deadline {
                            pending.push(Retry { call: q, wake, deadline, step: step + 1, error: e.to_string() });
                            continue;
                        }
                    }
                    result.map(|t| self.look(name, t)).map_err(|e| e.to_string())
                }
            };
            writeln!(out, "{}", result(&q["id"], r))?; out.flush()?;
            if let Some(x) = after && (!self.shown || self.was_shown(&q["id"], &mut later)) { x.run(self.client); }
        }
        // A closed input ends permission to retry. A pipe may still read the refusals.
        for r in pending { writeln!(out, "{}", result(&r.call["id"], Err(r.error)))?; }
        out.flush()?;
        Ok(())
    }
    /// The answer to this went out to the host. Without that word the message is not confirmed, and the broker gives it again.
    fn was_shown(&self, id: &Value, later: &mut VecDeque<Value>) -> bool {
        let until = Instant::now() + Duration::from_secs(5);
        loop { match self.from.recv_timeout(until.saturating_duration_since(Instant::now())) { Ok(q) if q["shown"] == *id => return true, Ok(q) => later.push_back(q), Err(_) => return false } }
    }
    /// Tells a program that has to look when there is something to see.
    fn look(&self, name: &str, t: String) -> String {
        if !self.plain { return t; }
        let t = t.replace("You will be given the answer when it arrives; do not wait or poll for it.", "The answer is not brought to you: call `inbox` for it, with `wait_s` if you have nothing else to do.");
        if self.waits(0) == Some(true) { format!("{t}\n\nMessages are waiting for you: call `inbox`.") } else if name == "agents" && t.is_empty() { "Nobody else is here.".into() } else { t }
    }
    /// Is there something? None if the broker does not say.
    fn waits(&self, seconds: u64) -> Option<bool> { self.client.call_in("delivery.wait", json!({"only_idle": false, "seconds": seconds}), Duration::from_secs(seconds + 5)).ok().map(|r| r["pending"].is_string()) }
    /// None: the host has given up on this call or is gone, so nothing may be taken for it.
    fn inbox(&self, q: &Value, later: &mut VecDeque<Value>, out: &mut dyn Write, can_wait: bool) -> anyhow::Result<Option<anyhow::Result<(String, Option<After>)>>> {
        let wait = q["params"]["arguments"]["wait_s"].as_u64().filter(|_| self.plain && can_wait).unwrap_or(0).min(LONGEST);
        let r = inbox(self.client, self.page); if wait == 0 || !matches!(r, Ok((_, None))) { return Ok(Some(r)); }
        let until = Instant::now() + Duration::from_secs(wait);
        while Instant::now() < until {
            match self.waits(1) { Some(true) => return Ok(Some(inbox(self.client, self.page))), Some(false) => {} None => std::thread::sleep(Duration::from_millis(500)) }
            loop { match self.from.try_recv() {
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(None),
                Ok(n) if n["method"] == "notifications/cancelled" && n["params"]["requestId"] == q["id"] => return Ok(None),
                Ok(n) if n["method"] == "tools/call" => { later.push_back(n); return Ok(Some(inbox(self.client, self.page))); }
                Ok(n) => if let Some(a) = simple(&n, self.plain, || None) { writeln!(out, "{a}")?; out.flush()?; },
            } }
        }
        Ok(Some(inbox(self.client, self.page)))
    }
}
/// Name and host of the session in which this program runs.
pub fn you(c: &Client) -> Option<(String, String)> {
    let l = c.call("participants.list", json!({})).ok()?; let a = l.as_array()?.iter().find(|a| a["you"] == true)?; Some((a["name"].as_str()?.into(), a["host"].as_str()?.into()))
}
/// Over stdio, for the host that started this. `page`: None if nobody has said how much the host shows.
pub fn serve(c: &Client, page: Option<usize>) -> anyhow::Result<()> {
    let plain = you(c).is_some_and(|y| y.1 == PLAIN);
    Server { client: c, page: page.unwrap_or(if plain { PAGE } else { usize::MAX }), plain, from: lines(std::io::BufReader::new(std::io::stdin())), shown: false }.run(&mut std::io::stdout(), &mut || Ok(()))
}
