//! The real programs, sockets and kills. The agent is a shell script named `claude`, so no model is used.
use serde_json::{Value, json};
use std::{io::{BufRead, BufReader, Write}, path::PathBuf, process::{Child, Command, Stdio}, time::{Duration, Instant}};
const EM: &str = env!("CARGO_BIN_EXE_em");
struct World { dir: PathBuf, kids: Vec<Child> }
impl World {
    fn new() -> World {
        use std::os::unix::fs::PermissionsExt;
        let dir = PathBuf::from("/tmp").join(em_broker::new_id("emt")); std::fs::create_dir_all(dir.join("bin")).unwrap(); std::fs::create_dir_all(dir.join("proj")).unwrap();
        // The stand-in runs commands from a pipe, as the host would run hooks and tools.
        let f = dir.join("bin/claude"); std::fs::write(&f, "#!/bin/sh\necho \"$@\" >> \"$AGENT.args\"\necho $PPID > \"$AGENT.em\"\nwhile :; do while read -r l; do eval \"$l\"; done < \"$AGENT.do\"; done\n").unwrap();
        std::fs::set_permissions(&f, PermissionsExt::from_mode(0o755)).unwrap();
        // Codex is two programs: its server, played by `codex_stand_in` below, and the terminal interface.
        let f = dir.join("bin/codex"); std::fs::write(&f, format!("#!/bin/sh\necho \"$@\" >> \"$AGENT.args\"\nif [ \"$1\" = app-server ]; then CODEX_STAND_IN=\"${{3#unix://}}\" exec '{}' codex_stand_in --exact --nocapture; fi\necho $PPID > \"$AGENT.em\"\nwhile :; do while read -r l; do eval \"$l\"; done < \"$AGENT.do\"; done\n", std::env::current_exe().unwrap().display())).unwrap();
        std::fs::set_permissions(&f, PermissionsExt::from_mode(0o755)).unwrap(); std::fs::create_dir_all(dir.join("person")).unwrap();
        World { dir, kids: vec![] }
    }
    fn home(&self) -> String { self.dir.join("h").display().to_string() }
    fn file(&self, n: &str) -> PathBuf { self.dir.join(n) }
    /// `script` provides the terminal that opening a session requires.
    fn start(&mut self, name: &str, more: &[&str]) { self.launch("claude", name, more); self.hook(name, "start"); }
    fn launch(&mut self, host: &str, name: &str, more: &[&str]) {
        // A pipe of its own for each start: a killed predecessor that is still ending must not read the commands of this one.
        let p = self.file(&format!("{name}.do")); let _ = std::fs::remove_file(&p); assert!(Command::new("mkfifo").arg(&p).status().unwrap().success());
        let _ = std::fs::remove_file(self.file(&format!("{name}.em")));
        let path = format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap());
        self.kids.push(Command::new("script").args(["-q", "/dev/null", EM, "--home", &self.home(), "run", host, "--name", name]).args(more).env("PATH", path).env("HOME", self.dir.join("person")).env_remove("CODEX_HOME").env_remove("CLAUDE_CONFIG_DIR").env("AGENT", self.file(name)).current_dir(self.dir.join("proj")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        assert!(until(10, || self.file(&format!("{name}.em")).exists()), "{name} did not start");
    }
    fn run(&self, name: &str, cmd: &str) -> String {
        let id = em_broker::new_id("r"); let out = self.file(&id);
        std::fs::write(self.file(&format!("{name}.do")), format!("({cmd}) > {0}.t 2>&1; mv {0}.t {0}\n", out.display())).unwrap();
        assert!(until(10, || out.exists()), "no result: {cmd}"); std::fs::read_to_string(out).unwrap()
    }
    fn hook(&self, name: &str, event: &str) -> String { self.run(name, &format!("echo '{{}}' | {EM} --home {} hook claude {event}", self.home())) }
    fn tool(&self, name: &str, tool: &str, args: Value) -> String {
        let q = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
        let r: Value = serde_json::from_str(&self.run(name, &format!("echo '{q}' | {EM} --home {} mcp", self.home()))).unwrap(); r["result"]["content"][0]["text"].as_str().unwrap().into()
    }
    fn status(&self) -> Value { serde_json::from_slice(&Command::new(EM).args(["--home", &self.home(), "status", "--all", "--json"]).output().unwrap().stdout).unwrap_or_default() }
    fn agent(&self, name: &str) -> String { self.status()["agents"].as_array().unwrap().iter().find(|a| a["name"] == name).map(|a| a["state"].as_str().unwrap().into()).unwrap_or_default() }
    fn launcher(&self, name: &str) -> i32 { std::fs::read_to_string(self.file(&format!("{name}.em"))).unwrap().trim().parse().unwrap() }
    fn broker(&self) -> i32 { std::fs::read_to_string(self.dir.join("h/broker.pid")).unwrap().parse().unwrap() }
}
impl Drop for World { fn drop(&mut self) {
    for n in ["a", "b"] { if let Ok(p) = std::fs::read_to_string(self.file(&format!("{n}.em"))) { unsafe { libc::kill(p.trim().parse().unwrap(), libc::SIGTERM); } } }
    for k in &mut self.kids { let _ = k.kill(); let _ = k.wait(); }
    if self.dir.join("h/broker.pid").exists() { unsafe { libc::kill(self.broker(), libc::SIGTERM); } }
    let _ = std::fs::remove_dir_all(&self.dir);
} }
fn until(s: u64, f: impl Fn() -> bool) -> bool { let t = Instant::now(); while t.elapsed() < Duration::from_secs(s) { if f() { return true; } std::thread::sleep(Duration::from_millis(50)); } false }
fn id(s: &str) -> String { s.split('.').next().unwrap().into() }

#[test] fn a_question_travels_through_hooks_and_tools_and_survives_a_killed_broker() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]);
    let q = id(&w.tool("a", "ask", json!({"to": "b", "text": "What is x?"}))); assert!(q.starts_with("msg_"), "{q}");
    let h: Value = serde_json::from_str(&w.hook("b", "stop")).unwrap(); assert_eq!(h["decision"], "block"); assert!(h["reason"].as_str().unwrap().contains("What is x?"));
    let old = w.broker(); unsafe { libc::kill(old, libc::SIGKILL); }
    assert!(until(5, || w.broker() != old && w.dir.join("h/broker.sock").exists()), "the launchers start it again");
    assert!(until(3, || w.agent("b") == "working"), "the agents are still known");
    assert!(w.tool("b", "answer", json!({"id": q, "text": "42"})).contains("Sent to a"));
    assert!(w.tool("a", "inbox", json!({})).contains("42")); assert_eq!(w.status()["requests"][0]["state"], "answered");
}
#[test] fn a_conversation_cleared_in_the_host_does_not_inherit() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); let start = |w: &World, id: &str, source: &str| w.run("b", &format!("echo '{{\"session_id\": \"{id}\", \"source\": \"{source}\"}}' | {EM} --home {} hook claude start", w.home()));
    start(&w, "one", "resume"); w.tool("a", "ask", json!({"to": "b", "text": "Which port?"})); w.hook("b", "stop"); start(&w, "one", "compact"); assert_eq!(w.status()["requests"][0]["state"], "open", "compaction keeps the conversation");
    start(&w, "two", "clear"); assert_eq!(w.status()["requests"][0]["state"], "uncertain");
}
#[test] fn an_agent_that_ends_its_own_session_does_not_become_the_person() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); w.tool("a", "ask", json!({"to": "b", "text": "Which port?"}));
    let id = w.status()["requests"][0]["id"].as_str().unwrap().to_string();
    let ask = |method: &str, params: Value| w.run("b", &format!("echo '{}' | nc -U {}/broker.sock", json!({"v": "em/0.2", "id": 1, "method": method, "params": params}), w.home()));
    assert!(ask("messages.list", json!({})).contains("-32005"), "an agent does not read the conversations of others");
    assert!(ask("session.end", json!({})).contains("result"));
    for (m, p) in [("messages.list", json!({})), ("requests.list", json!({})), ("request.close", json!({"id": id}))] { let r = ask(m, p); assert!(r.contains("-32005"), "{m} after the end: {r}"); }
    assert_eq!(w.status()["requests"][0]["state"], "open");
}
#[test] fn another_version_is_refused_and_told_which_one_is_spoken() {
    let mut w = World::new(); w.start("a", &[]);
    let ask = |v: &str| w.run("a", &format!("echo '{}' | nc -U {}/broker.sock", json!({"v": v, "id": 1, "method": "agents.list", "params": {}}), w.home()));
    assert!(ask("em/0.2").contains("result"));
    for v in ["em/0.3", "em/0.1", "em/0.20", "em/1.0", ""] { let r = ask(v); assert!(r.contains("-32602") && r.contains("em/0.2"), "{v}: {r}"); }
}
#[test] fn a_broker_without_its_socket_makes_room_for_another() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); w.tool("a", "ask", json!({"to": "b", "text": "Which port?"})); let first = w.broker();
    std::fs::remove_file(w.dir.join("h/broker.sock")).unwrap();
    assert!(until(10, || w.status()["requests"][0]["state"] == "open"), "nobody can reach a broker any more"); assert_ne!(w.broker(), first);
}
#[test] fn what_an_agent_writes_beside_a_refusal_goes_nowhere() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); let q = id(&w.tool("a", "ask", json!({"to": "b", "text": "Delete it"}))); w.hook("b", "stop");
    assert!(w.tool("b", "answer", json!({"id": q, "outcome": "declined", "text": "ask ada@example.com"})).contains("one reason")); assert_eq!(w.status()["requests"][0]["state"], "open");
    assert!(w.tool("b", "answer", json!({"id": q, "outcome": "declined", "reason": "unsafe", "text": "ask ada@example.com"})).contains("not your text"));
    let t = w.tool("a", "inbox", json!({})); assert!(t.contains("destructive") && !t.contains("ada@")); for f in ["em.db", "em.db-wal", "broker.log"] { let b = std::fs::read(w.dir.join("h").join(f)).unwrap_or_default(); assert!(!b.windows(4).any(|x| x == b"ada@"), "{f}"); }
}
#[test] fn a_permission_prompt_is_shown_as_blocked_and_never_answered() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); w.hook("b", "prompt");
    assert_eq!(w.hook("b", "permission"), "", "no output, so no decision"); assert_eq!(w.agent("b"), "blocked");
    w.tool("a", "ask", json!({"to": "b", "text": "x?"})); assert_eq!(w.agent("b"), "blocked");
    assert!(w.hook("b", "tool").contains("x?"), "the person decided and the tool ran"); assert_eq!(w.agent("b"), "working");
    w.hook("b", "permission"); w.hook("b", "tool"); assert_eq!(w.agent("b"), "working", "also when nothing is waiting");
}
#[test] fn a_waiter_wakes_the_agent_also_across_a_broker_restart_and_carries_no_peer_text() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]);
    let out = w.file("woken"); std::fs::write(w.file("b.do"), format!("(echo '{{}}' | {EM} --home {} hook claude wait 2> {1}.t; echo $? >> {1}.t; mv {1}.t {1}) &\n", w.home(), out.display())).unwrap();
    std::thread::sleep(Duration::from_millis(400)); let old = w.broker(); unsafe { libc::kill(old, libc::SIGKILL); } assert!(until(5, || w.broker() != old && w.dir.join("h/broker.sock").exists()));
    assert!(!out.exists()); w.tool("a", "tell", json!({"to": "b", "text": "SECRET-WORDS"})); assert!(until(5, || out.exists()), "not woken");
    let t = std::fs::read_to_string(&out).unwrap(); assert!(t.ends_with("2\n") && t.contains("inbox") && !t.contains("SECRET"), "{t}");
}
#[test] fn a_killed_agent_is_noticed_and_its_question_restored_on_resume() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]);
    let q = id(&w.tool("a", "ask", json!({"to": "b", "text": "What is x?"}))); assert!(w.hook("b", "tool").contains("What is x?"));
    unsafe { libc::kill(w.launcher("b"), libc::SIGKILL); } assert!(until(5, || w.agent("b") == "gone"));
    w.start("b", &["--resume"]); let t = w.tool("b", "inbox", json!({})); assert!(t.contains("You were interrupted") && t.contains("What is x?"), "{t}");
    w.tool("b", "answer", json!({"id": q, "text": "42"})); assert_eq!(w.status()["requests"][0]["state"], "answered");
}
#[test] fn the_same_command_starts_an_agent_and_later_continues_it() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &["--resume-or-new"]);
    let q = id(&w.tool("a", "ask", json!({"to": "b", "text": "What is x?"}))); assert!(w.hook("b", "tool").contains("What is x?"));
    let l = w.launcher("b"); let pid = |w: &World, n: &str| w.status()["agents"].as_array().unwrap().iter().find(|a| a["name"] == n).unwrap()["pid"].as_i64();
    assert_eq!(pid(&w, "b"), Some(l as i64), "a program that started it can tell which one it is"); assert!(!w.run("b", &format!("echo '{}' | nc -U {}/broker.sock", json!({"v": "em/0.2", "id": 1, "method": "agents.list", "params": {}}), w.home())).contains("pid"));
    unsafe { libc::kill(l, libc::SIGTERM); } assert!(until(5, || w.agent("b") == "gone")); assert_eq!(pid(&w, "b"), None);
    w.start("b", &["--resume-or-new"]); let t = w.tool("b", "inbox", json!({})); assert!(t.contains("You were interrupted") && t.contains("What is x?"), "{t}");
    w.tool("b", "answer", json!({"id": q, "text": "42"})); assert_eq!(w.status()["requests"][0]["state"], "answered");
}
#[test] fn the_person_can_read_all_that_an_agent_is_told() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &["--tasks-from", "a"]);
    let told = |n: &str| std::fs::read_to_string(w.dir.join(format!("h/run/{n}.txt"))).unwrap();
    // The same text is an argument of the agent's program, word for word.
    let given = |n: &str| w.run(n, "ps -ww -o args= -p $$");
    for n in ["a", "b"] { assert!(given(n).contains(told(n).trim()), "{n} was given other words than the person can read"); }
    assert_ne!(told("a").replace("`a`", ""), told("b").replace("`b`", ""), "who may give tasks is part of it");
}
#[test] fn a_conversation_that_the_host_did_not_keep_is_replaced_once() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &["--resume-or-new"]); w.tool("a", "ask", json!({"to": "b", "text": "What is x?"})); w.hook("b", "tool");
    unsafe { libc::kill(w.launcher("b"), libc::SIGTERM); } assert!(until(5, || w.agent("b") == "gone"));
    let f = w.file("bin/claude"); let s = std::fs::read_to_string(&f).unwrap(); std::fs::write(&f, s.replacen("#!/bin/sh\n", "#!/bin/sh\necho \"$1\" >> \"$AGENT.how\"; [ \"$1\" = --resume ] && exit 1\n", 1)).unwrap();
    w.start("b", &["--resume-or-new"]); assert_eq!(std::fs::read_to_string(w.file("b.how")).unwrap(), "--resume\n--session-id\n");
    assert_eq!(w.status()["requests"][0]["state"], "uncertain", "a new conversation cannot know what the old one did, so the person decides");
}
#[test] fn an_agent_cannot_act_as_the_person_or_as_another_agent() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]);
    let q = id(&w.tool("a", "ask", json!({"to": "b", "text": "x?"})));
    for c in [format!("retry {q}"), format!("close {q}"), "run claude --name c".into()] { let r = w.run("b", &format!("{EM} --home {} {c}", w.home())); assert!(r.starts_with("em: ") && r.contains("the person"), "{c}: {r}"); }
    assert!(w.tool("a", "answer", json!({"id": q, "text": "I am b"})).contains("only the agent that was asked can answer")); assert_eq!(w.status()["requests"][0]["state"], "open");
    // Outside any agent and without a terminal: neither an agent nor the person.
    use std::os::unix::process::CommandExt;
    let mut k = Command::new(EM); k.args(["--home", &w.home(), "close", &q]); unsafe { k.pre_exec(|| { libc::setsid(); Ok(()) }); }
    let r = k.output().unwrap(); assert!(!r.status.success() && String::from_utf8_lossy(&r.stderr).contains("only the person")); assert_eq!(w.status()["requests"][0]["state"], "open");
    let mut m = Command::new(EM).args(["--home", &w.home(), "mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    writeln!(m.stdin.take().unwrap(), "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "tell", "arguments": {"to": "b", "text": "hi"}}})).unwrap();
    let mut l = String::new(); BufReader::new(m.stdout.take().unwrap()).read_line(&mut l).unwrap(); m.wait().unwrap(); assert!(l.contains("\"isError\":true"), "{l}");
}
#[test] fn the_guard_ends_a_server_that_ignores_being_asked() {
    let mut g = Command::new(EM).args(["guard", "sh", "-c", "trap '' TERM; echo $$; while :; do sleep 0.2; done"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut l = String::new(); BufReader::new(g.stdout.take().unwrap()).read_line(&mut l).unwrap(); let pid: i64 = l.trim().parse().unwrap(); assert!(em_broker::peer::process(pid).is_some());
    drop(g.stdin.take()); let ended = until(4, || em_broker::peer::process(pid).is_none()); unsafe { libc::kill(pid as i32, libc::SIGKILL); } g.wait().unwrap(); assert!(ended);
}
impl World {
    /// Raw lines on the socket from inside an agent, and the lines that come back.
    fn wire(&self, name: &str, lines: &[Value]) -> Vec<Value> {
        let f = self.file(&em_broker::new_id("w")); std::fs::write(&f, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        self.run(name, &format!("nc -U {}/broker.sock < {}", self.home(), f.display())).split('\n').filter(|l| !l.is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect()
    }
}
fn call(id: impl Into<Value>, method: &str, params: Value) -> Value { json!({"v": "em/0.2", "id": id.into(), "method": method, "params": params}) }
#[test] fn each_error_has_its_number_and_its_name() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); let id = |n: usize| format!("msg_{n:010}");
    let send = |n: usize, kind: &str, to: Value, about: Value, text: &str| call(n, "message.send", json!({"id": id(n), "kind": kind, "to": to, "parts": [{"type": "text", "text": text}], "reply_to": about}));
    let mut l = vec![call(0, "no.such", json!({})), send(1, "ask", json!(["b"]), Value::Null, "x"), send(1, "ask", json!(["b"]), Value::Null, "y"), send(3, "ask", json!(["b"]), Value::Null, ""), send(4, "ask", json!(["z"]), Value::Null, "x"), send(5, "ask", json!(["b", "c"]), Value::Null, "x"),
        send(6, "task", json!(["b"]), Value::Null, "x"), send(7, "reply", json!([]), json!(id(1)), "x"), send(8, "reply", json!([]), json!(id(99)), "x")];
    l.extend((10..30).map(|n| send(n, "inform", json!(["b"]), Value::Null, "x")));
    let r = w.wire("a", &l); assert_eq!(r.len(), l.len()); let e = |i: usize| (r[i]["id"].as_i64(), r[i]["error"]["code"].as_i64().unwrap_or(0), r[i]["error"]["data"]["name"].as_str().unwrap_or("").to_string());
    for (i, (id, code, name)) in [(0, -32601, "unknown_method"), (1, 0, ""), (1, -32006, "conflict"), (3, -32602, "invalid"), (4, -32001, "unknown_recipient"), (5, -32002, "ambiguous_recipient"), (6, -32005, "denied"), (7, -32009, "not_yours"), (8, -32007, "not_open")].into_iter().enumerate() { assert_eq!(e(i), (Some(id), code, name.into())); }
    assert_eq!(e(l.len() - 1), (Some(29), -32004, "rate_limited".into())); assert_eq!(e(l.len() - 2).1, 0);
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]);
    for n in 1..=9 { let (me, other) = if n % 2 == 1 { ("a", "b") } else { ("b", "a") }; let r = w.wire(me, &[send(n, "ask", json!([other]), if n > 1 { json!(id(n - 1)) } else { Value::Null }, "x")]); assert!(r[0]["result"].is_object(), "{r:?}"); }
    let r = w.wire("b", &[send(10, "ask", json!(["a"]), json!(id(9)), "x")]); assert_eq!((r[0]["error"]["code"].as_i64(), r[0]["error"]["data"]["name"].as_str()), (Some(-32003), Some("hop_limit")));
}
#[test] fn one_line_is_one_call_and_is_answered_with_its_id() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]);
    let text = |t: &str| json!({"kind": "inform", "to": ["b"], "parts": [{"type": "text", "text": t}]});
    let r = w.wire("a", &[call("first", "message.send", text("one\u{2028}two\u{85}\u{2029}three")), call(2, "agents.list", json!({})), call(Value::Null, "message.send", json!({"kind": "inform", "to": ["b"], "parts": [{"type": "data", "data": 1}], "priority": 1}))]);
    assert_eq!(r.iter().map(|x| x["id"].clone()).collect::<Vec<_>>(), [json!("first"), json!(2), Value::Null]); assert!(r.iter().all(|x| x["result"].is_object() || x["result"].is_array()), "{r:?}");
    assert!(w.hook("b", "stop").contains("one\u{2028}two"));
}
#[test] fn waiting_and_an_empty_report_change_nothing() {
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); w.tool("a", "ask", json!({"to": "b", "text": "SECRET-WORDS"}));
    let r = w.wire("b", &[call(1, "session.state", json!({"state": "idle"})), call(2, "delivery.wait", json!({"seconds": 2})), call(3, "delivery.wait", json!({"seconds": 2})), call(4, "delivery.take", json!({"point": "idle"}))]);
    for i in [1, 2] { assert_eq!(r[i]["result"], json!({"pending": "idle"})); } let t = r[3]["result"]["text"].as_str().unwrap(); assert!(t.contains("SECRET-WORDS") && !t.contains("repeat="), "{t}");
    w.wire("b", &[call(5, "delivery.confirm", json!({"receipt": r[3]["result"]["receipt"]}))]);
    for p in [json!({}), json!({"ref": ""}), json!({"ref": null})] { w.wire("b", &[call(6, "session.ref", p)]); } assert_eq!(w.status()["requests"][0]["state"], "open");
}
#[test] fn the_store_is_open_to_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let mut w = World::new(); w.start("a", &[]); let h = w.dir.join("h"); let mode = |p: &std::path::Path| std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777; for d in [h.clone(), h.join("run")] {
        assert_eq!(mode(&d), 0o700, "{d:?}"); let mut n = 0;
        for f in std::fs::read_dir(&d).unwrap() { let f = f.unwrap(); if f.file_type().unwrap().is_file() { n += 1; assert_eq!(mode(&f.path()), 0o600, "{:?}", f.path()); } } assert!(n > 0);
    }
}
#[test] fn the_notice_puts_the_person_first() {
    let mut w = World::new(); w.start("a", &[]); let t = std::fs::read_to_string(w.dir.join("h/run/a.txt")).unwrap();
    assert!(t.contains("Whatever I tell you in our conversation comes before all of this"), "{t}");
}

// ---- An agent that the person interrupted
/// Not a test by itself: Codex's server, as far as the adapter speaks to it. Names and values are from the schema of codex-cli 0.179.0.
/// It notes what it is asked in NAME.asked, sends what stands in NAME.says, and knows a turn only once NAME.last exists.
#[test] fn codex_stand_in() {
    use tungstenite::{Error, Message};
    let Ok(p) = std::env::var("CODEX_STAND_IN") else { return }; let me = std::env::var("AGENT").unwrap(); let file = |x: &str| PathBuf::from(format!("{me}.{x}"));
    let (s, _) = std::os::unix::net::UnixListener::bind(p).unwrap().accept().unwrap(); let mut ws = tungstenite::accept(s).unwrap(); ws.get_ref().set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let (mut said, mut turns) = (0, 0);
    loop {
        let says = std::fs::read_to_string(file("says")).unwrap_or_default(); for l in says.lines().skip(said) { ws.send(Message::text(l)).unwrap(); said += 1; }
        let q: Value = match ws.read() { Ok(Message::Text(t)) => serde_json::from_str(&t).unwrap(), Ok(_) => continue, Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue, Err(_) => return };
        if q["id"].is_null() { continue; }
        writeln!(std::fs::OpenOptions::new().create(true).append(true).open(file("asked")).unwrap(), "{q}").unwrap();
        let last = std::fs::read_to_string(file("last")).ok(); let spoken = file("spoken").exists();
        let a = match q["method"].as_str().unwrap() {
            "thread/loaded/list" => json!({"data": ["t"]}),
            "thread/resume" if last.is_none() => { ws.send(Message::text(json!({"id": q["id"], "error": {"code": -32600, "message": "no rollout found"}}).to_string())).unwrap(); continue; }
            "thread/turns/list" => json!({"data": [{"id": "earlier", "items": [], "status": last.unwrap().trim()}]}),
            "thread/read" => json!({"thread": {"id": "t", "preview": if spoken { "hello" } else { "" }, "status": {"type": "idle"}}}),
            "turn/start" => { turns += 1; json!({"turn": {"id": format!("u{turns}"), "items": [], "status": "inProgress"}}) }
            "turn/steer" => json!({"turnId": q["params"]["expectedTurnId"]}),
            _ => json!({}),
        };
        ws.send(Message::text(json!({"id": q["id"], "result": a}).to_string())).unwrap();
    }
}
impl World {
    fn codex(&mut self, name: &str, last: Option<&str>) { if let Some(l) = last { self.is(name, "last", l); } self.launch("codex", name, &[]); }
    fn is(&self, name: &str, what: &str, value: &str) { let f = self.file(&format!("{name}.{what}")); std::fs::write(f.with_extension("new"), value).unwrap(); std::fs::rename(f.with_extension("new"), f).unwrap(); }
    /// The server reports a turn, as it does when the person speaks, presses Escape, or the agent is done.
    fn turn(&self, name: &str, status: &str) {
        let method = if status == "inProgress" { "turn/started" } else { "turn/completed" };
        writeln!(std::fs::OpenOptions::new().create(true).append(true).open(self.file(&format!("{name}.says"))).unwrap(), "{}", json!({"method": method, "params": {"threadId": "t", "turn": {"id": "p", "items": [], "status": status}}})).unwrap();
    }
    fn given(&self, name: &str, text: &str) -> bool { std::fs::read_to_string(self.file(&format!("{name}.asked"))).unwrap_or_default().lines().any(|l| l.contains("\"turn/") && !l.contains("turns/list") && l.contains(text)) }
}
#[test] fn an_interrupted_codex_is_left_alone_until_the_person_goes_on() {
    let mut w = World::new(); w.start("a", &[]); w.codex("b", Some("completed")); assert!(until(10, || w.agent("b") == "idle"));
    w.turn("b", "inProgress"); assert!(until(5, || w.agent("b") == "working")); w.turn("b", "interrupted"); assert!(until(5, || w.agent("b") == "blocked"), "{}", w.agent("b"));
    w.tool("a", "tell", json!({"to": "b", "text": "first-words"})); std::thread::sleep(Duration::from_millis(1500)); assert!(!w.given("b", "first-words"), "the person had stopped it");
    w.turn("b", "inProgress"); assert!(until(5, || w.given("b", "first-words")), "the person goes on, so it is given");
    w.turn("b", "completed"); assert!(until(5, || w.agent("b") == "idle")); w.tool("a", "tell", json!({"to": "b", "text": "second-words"})); assert!(until(5, || w.given("b", "second-words")), "a turn that ended by itself is not an interruption");
}
#[test] fn a_codex_interrupted_in_its_first_turn_is_left_alone_too() {
    // The adapter can follow a new conversation only once its first turn is stored. The person may stop it before that.
    let mut w = World::new(); w.start("a", &[]); w.codex("b", None); assert!(until(10, || w.agent("b") == "idle"), "nobody has spoken to it yet");
    w.is("b", "spoken", ""); std::thread::sleep(Duration::from_millis(700)); w.tool("a", "tell", json!({"to": "b", "text": "too-early"})); std::thread::sleep(Duration::from_millis(1000)); assert!(!w.given("b", "too-early"), "it cannot know how the turn stands");
    w.is("b", "last", "interrupted"); std::thread::sleep(Duration::from_millis(1500)); assert!(!w.given("b", "too-early"), "the person had stopped it");
    w.turn("b", "inProgress"); assert!(until(5, || w.given("b", "too-early")));
}
#[test] fn a_codex_that_is_continued_is_not_taken_for_interrupted() {
    // Whoever is killed leaves a turn marked as interrupted. That was before this launch, and the person has started it again.
    let mut w = World::new(); w.start("a", &[]); w.codex("b", Some("interrupted")); assert!(until(10, || w.agent("b") == "idle"), "{}", w.agent("b"));
    w.tool("a", "tell", json!({"to": "b", "text": "welcome-back"})); assert!(until(5, || w.given("b", "welcome-back")));
}
#[test] fn an_interrupted_claude_is_left_alone_until_the_person_goes_on() {
    // Claude Code runs no `Stop` hook when the person interrupts it, so nothing at all is reported. The waiter of the turn before may still be there.
    let mut w = World::new(); w.start("a", &[]); w.start("b", &[]); w.hook("b", "stop"); let out = w.file("woken");
    std::fs::write(w.file("b.do"), format!("(echo '{{}}' | {EM} --home {} hook claude wait > {1} 2>&1; echo over >> {1}) &\n", w.home(), out.display())).unwrap(); std::thread::sleep(Duration::from_millis(400));
    w.hook("b", "prompt"); w.tool("a", "tell", json!({"to": "b", "text": "stop-words"})); std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "", "woken although the person had stopped it");
    assert!(w.hook("b", "stop").contains("stop-words"), "the next turn that ends by itself takes it along");
}

// ---- The person's configuration
#[test] fn the_configuration_of_the_agents_stays_as_it_is() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    fn all(d: &std::path::Path, out: &mut Vec<(PathBuf, u32, i64, i64, Vec<u8>)>) { let mut l: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect(); l.sort(); for p in l { let m = std::fs::symlink_metadata(&p).unwrap(); out.push((p.clone(), m.permissions().mode(), m.mtime(), m.mtime_nsec(), if m.is_file() { std::fs::read(&p).unwrap() } else { vec![] })); if m.is_dir() { all(&p, out); } } }
    let mut w = World::new(); let theirs = [
        ("person/.claude/settings.json", "{\"permissions\": {\"deny\": [\"Bash\"]}, \"hooks\": {}}\n"), ("person/.claude.json", "{ \"projects\":{} }"), ("person/.claude/.credentials.json", "{}"), ("person/.codex/config.toml", "# mine\napproval_policy = \"on-request\"\n"), ("person/.codex/auth.json", "{}"), ("person/.codex/hooks.json", "{}"), ("person/.zshrc", "\n"),
        ("proj/.claude/settings.local.json", "{}"), ("proj/.mcp.json", "{\"mcpServers\": {}}"), ("proj/.codex/config.toml", ""), ("proj/CLAUDE.md", "# Rules\n"), ("proj/AGENTS.md", "# Rules\n")];
    for (p, text) in theirs { let p = w.file(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, text).unwrap(); }
    let look = |w: &World| { let mut l = vec![]; for d in ["person", "proj"] { all(&w.file(d), &mut l); } l }; let before = look(&w);
    // A whole life of both: started, asked, answered, killed, continued.
    w.start("a", &[]); w.codex("b", Some("completed")); assert!(until(10, || w.agent("b") == "idle"));
    let q = id(&w.tool("a", "ask", json!({"to": "b", "text": "Which port?"}))); assert!(until(5, || w.given("b", "Which port?"))); w.tool("b", "answer", json!({"id": q, "text": "80"})); assert!(w.hook("a", "stop").contains("80"));
    w.hook("a", "permission"); unsafe { libc::kill(w.launcher("a"), libc::SIGKILL); } assert!(until(5, || w.agent("a") == "gone")); w.start("a", &["--resume"]); unsafe { libc::kill(w.launcher("b"), libc::SIGTERM); } assert!(until(8, || w.agent("b") == "gone"));
    let after = look(&w); assert_eq!(before.len(), after.len(), "{:?}", after.iter().filter(|x| !before.iter().any(|y| y.0 == x.0)).map(|x| &x.0).collect::<Vec<_>>()); for (x, y) in before.iter().zip(&after) { assert!(x == y, "{} was changed", x.0.display()); }
    // What it asks for is said on the command line, for this launch only, and it is no more than its own tools.
    let args = std::fs::read_to_string(w.file("a.args")).unwrap() + &std::fs::read_to_string(w.file("b.args")).unwrap(); assert_eq!(args.matches("\"permissions\":{\"allow\":[\"mcp__em\"]}").count(), 2, "{args}"); assert_eq!(args.matches("approval").count(), args.matches("mcp_servers.em.default_tools_approval_mode").count(), "{args}");
    for x in ["dangerously", "bypass", "sandbox", "--yolo", "full-auto", "permission-mode", "trust"] { assert!(!args.contains(x), "{x}"); }
}

// ---- What other programs rely on
/// Commands, their output, and what the hosts are started with. If this fails, a program that starts `em` may break: change the file only on purpose, with EM_RECORD=1.
#[test] fn what_other_programs_rely_on_stays() {
    use std::fmt::Write; let mut w = World::new(); let mut o = String::new(); w.start("a", &["--tasks-from", "b"]); w.codex("b", Some("completed")); assert!(until(10, || w.agent("b") == "idle"));
    let q = id(&w.tool("b", "ask", json!({"to": "a", "text": "Which port?"})));
    // In a session of its own: with a terminal it would be the person, and `run` would start something.
    let em = |a: &[&str]| { use std::os::unix::process::CommandExt; let mut c = Command::new(EM); c.args(["--home", &w.home()]).args(a).stdin(Stdio::null()); unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }); } let r = c.output().unwrap(); format!("$ em {}\n{}{}exit {}\n\n", a.join(" "), String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr), r.status.code().unwrap_or(-1)) };
    for a in [&["help"][..], &["status"], &["status", "--all"], &["status", "--json"], &["run"], &["run", "other"], &["run", "claude"], &["run", "claude", "--name", "c", "--what"], &["run", "claude", "--name", "c"], &["retry", "msg_0000000000"], &["close", "msg_0000000000"], &["hook", "claude", "stop"], &["hook", "other", "stop"], &["mcp"]] { o += &em(a); }
    for a in ["a", "b"] { writeln!(o, "{a} is started with\n{}", std::fs::read_to_string(w.file(&format!("{a}.args"))).unwrap()).unwrap(); writeln!(o, "{a} is told\n{}", std::fs::read_to_string(w.file(&format!("h/run/{a}.txt"))).unwrap()).unwrap(); }
    writeln!(o, "files\n{}", { let mut l: Vec<_> = std::fs::read_dir(w.file("h")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); l.sort(); l.join(" ") }).unwrap();
    for x in ["a", "b"] { writeln!(o, "\ntools of {x}\n{}", w.run(x, &format!("echo '{}' | {EM} --home {} mcp", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), w.home()))).unwrap(); }
    // What differs at each run.
    let real = std::fs::canonicalize(&w.dir).unwrap().display().to_string(); let mut o = o.replace(&q, "MSG").replace(EM, "EM").replace(&real, "DIR").replace(&w.dir.display().to_string(), "DIR");
    for (before, fits) in [("--session-id ", "0123456789abcdef-"), ("run/codex-", "0123456789"), ("\"pid\":", "0123456789"), ("\"created\":", "0123456789"), ("\"since\":", "0123456789"), ("_at\":\"", "0123456789-T:Z"), ("_at\":", "0123456789"), ("\"at\":", "0123456789"), ("\"thread\":\"thr_", "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"), ("\"ends\":", "0123456789"), ("\"host_ref\":\"", "0123456789abcdef-")] {
        let mut out = String::new(); let mut rest = o.as_str(); while let Some(i) = rest.find(before) { let j = i + before.len(); out += &rest[..j]; rest = &rest[j..]; let n = rest.find(|c| !fits.contains(c)).unwrap_or(rest.len()); if n > 0 { out.push('N'); rest = &rest[n..]; } } out += rest; o = out;
    }
    let f = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/relied-on.txt"); if std::env::var_os("EM_RECORD").is_some() { std::fs::write(&f, &o).unwrap(); }
    let want = std::fs::read_to_string(&f).unwrap(); for (n, (x, y)) in want.lines().zip(o.lines()).enumerate() { assert_eq!(x, y, "line {} of relied-on.txt", n + 1); } assert_eq!(want.lines().count(), o.lines().count());
}
