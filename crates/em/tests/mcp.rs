//! Any program that uses MCP servers: started in a terminal, or connecting from outside after the person allowed it.
mod world;
use serde_json::{Value, json};
use std::{io::{BufRead, BufReader, Read, Write}, process::{Child, ChildStdin, Stdio}, sync::{Arc, Mutex, mpsc}, time::{Duration, Instant}};
use world::*;

/// A program that uses one MCP server.
struct App { k: Child, to: Option<ChildStdin>, from: mpsc::Receiver<Value>, n: u64 }
impl App {
    fn new(mut c: std::process::Command) -> App {
        let mut k = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap(); let (tx, from) = mpsc::channel(); let o = k.stdout.take().unwrap();
        std::thread::spawn(move || for l in BufReader::new(o).lines().map_while(Result::ok) { if tx.send(serde_json::from_str(&l).unwrap()).is_err() { break; } });
        App { to: k.stdin.take(), k, from, n: 0 }
    }
    /// Started by this test, which so becomes the application.
    fn from_outside(w: &World, name: &str) -> App { let mut c = std::process::Command::new(EM); c.args(["--home", &w.home(), "mcp", "--as", name]); App::new(c) }
    fn send(&mut self, method: &str, params: Value) -> u64 { self.n += 1; let n = self.n; self.line(json!({"jsonrpc": "2.0", "id": n, "method": method, "params": params})); n }
    fn line(&mut self, v: Value) { writeln!(self.to.as_mut().unwrap(), "{v}").unwrap(); }
    fn call(&mut self, tool: &str, args: Value) -> u64 { self.send("tools/call", json!({"name": tool, "arguments": args})) }
    fn next(&self, s: u64) -> Option<Value> { self.from.recv_timeout(Duration::from_secs(s)).ok() }
    fn tool(&mut self, tool: &str, args: Value) -> (String, bool) { let n = self.call(tool, args); let r = self.next(55).unwrap(); assert_eq!(r["id"], n); (r["result"]["content"][0]["text"].as_str().unwrap().into(), r["result"]["isError"] == true) }
}
impl Drop for App { fn drop(&mut self) { let _ = self.k.kill(); let _ = self.k.wait(); } }

/// The person's terminal in which `em run mcp` waits for an application.
struct Terminal { k: Child, to: Option<ChildStdin>, seen: Arc<Mutex<String>> }
impl Terminal {
    fn new(w: &World, name: &str) -> Terminal {
        let mut k = in_terminal(&["--home", &w.home(), "run", "mcp", "--name", name]).current_dir(w.file("proj")).env("HOME", w.file("person")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let seen = Arc::new(Mutex::new(String::new())); let (s, mut o) = (seen.clone(), k.stdout.take().unwrap());
        std::thread::spawn(move || { let mut b = [0; 4096]; while let Ok(n @ 1..) = o.read(&mut b) { s.lock().unwrap().push_str(&String::from_utf8_lossy(&b[..n])); } });
        let t = Terminal { to: k.stdin.take(), k, seen }; t.shows("An application can now connect", 1); t
    }
    fn count(&self, text: &str) -> usize { self.seen.lock().unwrap().matches(text).count() }
    fn shows(&self, text: &str, n: usize) { assert!(until(20, || self.count(text) >= n), "no {text:?} in {}", self.seen.lock().unwrap()); }
    fn types(&mut self, l: &str) { let t = self.to.as_mut().unwrap(); writeln!(t, "{l}").unwrap(); t.flush().unwrap(); }
}
impl Drop for Terminal { fn drop(&mut self) { let _ = self.k.kill(); let _ = self.k.wait(); } }
fn state(w: &World, id: &str) -> String { w.status()["requests"].as_array().unwrap().iter().find(|r| r["id"] == id).map(|r| r["state"].as_str().unwrap().into()).unwrap_or_default() }

#[test] fn a_program_in_a_terminal_asks_and_reads_the_answer_itself() {
    let mut w = World::new(); w.start("a", &[]); w.launch("mcp", "b", &["--", "claude"]);
    // What it is told, as the person can read it, and that nothing is brought to it.
    let q = |m: &str| -> Value { serde_json::from_str(&w.run("b", &format!("echo '{}' | {EM} --home {} mcp", json!({"jsonrpc": "2.0", "id": 1, "method": m, "params": {"protocolVersion": "2025-06-18"}}), w.home()))).unwrap() };
    let told = q("initialize")["result"]["instructions"].as_str().unwrap().to_string(); assert_eq!(told, std::fs::read_to_string(w.dir.join("h/run/b.txt")).unwrap().trim()); assert!(told.contains("Nothing is brought to you") && told.contains("cannot approve anything for me"));
    let list = q("tools/list").to_string(); assert!(list.contains("wait_s") && !list.contains("do not wait or poll"), "{list}");
    let asked = w.tool("b", "ask", json!({"to": "a", "text": "Which port?"})); assert!(asked.contains("call `inbox` for it") && !asked.contains("do not wait or poll"), "{asked}"); let n = id(&asked);
    assert!(w.hook("a", "tool").contains("Which port?")); w.tool("a", "answer", json!({"id": n, "text": "8080"}));
    // Every other tool says that something waits.
    assert!(w.tool("b", "agents", json!({})).contains("Messages are waiting for you: call `inbox`"));
    assert!(w.tool("b", "inbox", json!({})).contains("8080")); assert_eq!(state(&w, &n), "answered"); assert!(w.tool("b", "inbox", json!({})).starts_with("Nothing is waiting"));
    // And it is asked in turn.
    let n = id(&w.tool("a", "ask", json!({"to": "b", "text": "Which colour?"}))); assert!(w.tool("b", "inbox", json!({"wait_s": 5})).contains("Which colour?"));
    w.tool("b", "answer", json!({"id": n, "text": "Red"})); assert_eq!(state(&w, &n), "answered");
    w.tool("a", "task", json!({"to": "b", "text": "Delete it"})); assert!(!w.status().to_string().contains("Delete it") && !w.tool("b", "inbox", json!({})).contains("Delete it"), "it takes no tasks");
}
#[test] fn it_takes_no_tasks_and_no_conversation_to_resume() {
    let w = World::new(); for more in [&["--tasks-from", "a"][..], &["--resume"], &["--resume-or-new"]] {
        let o = in_terminal(&[&["--home", &w.home(), "run", "mcp", "--name", "b"], more].concat()).current_dir(w.file("proj")).stdin(Stdio::null()).output().unwrap(); let t = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(t.contains("em cannot see when its conversation changes") || t.contains("does not know the conversations"), "{more:?}: {t}"); assert!(!w.dir.join("h/broker.pid").exists());
    }
}
#[test] fn an_application_is_let_in_by_the_person_only() {
    let mut w = World::new(); w.start("a", &[]);
    // Before anybody has started it: the application gets its tools, and is told what is missing.
    let mut x = App::from_outside(&w, "b"); x.send("initialize", json!({"protocolVersion": "2025-06-18"})); assert_eq!(x.next(5).unwrap()["result"]["serverInfo"]["name"], "em"); x.send("tools/list", json!({})); assert!(x.next(5).unwrap()["result"]["tools"].as_array().unwrap().len() == 7);
    let (t, bad) = x.tool("ask", json!({"to": "a", "text": "early"})); assert!(bad && t.contains("nothing was done") && t.contains("em run mcp --name b"), "{t}");
    let mut p = Terminal::new(&w, "b"); p.types("y"); std::thread::sleep(Duration::from_millis(300)); // typed before the question: no answer to it
    let n = x.call("ask", json!({"to": "a", "text": "Which port?"})); p.shows("Allow it? [y/N]", 1); assert!(p.count(&format!("(process {})", std::process::id())) == 1, "the application is named, not our own helper");
    assert!(x.next(2).is_none() && p.count("Allowed") == 0 && !w.status().to_string().contains("Which port?"), "nothing happens before the person says yes");
    p.types("y"); let r = x.next(10).unwrap(); assert_eq!(r["id"], n); let q = id(r["result"]["content"][0]["text"].as_str().unwrap()); assert!(q.starts_with("msg_"), "{r}");
    // A second server of the same application is not asked about again.
    let mut y = App::from_outside(&w, "b"); assert!(y.tool("agents", json!({})).0.contains("b (you)")); assert_eq!(p.count("Allow it?"), 1);
    // A waiting call gets the answer as soon as it is there.
    let start = Instant::now(); let n = x.call("inbox", json!({"wait_s": 40})); assert!(x.next(1).is_none()); assert!(w.hook("a", "tool").contains("Which port?")); w.tool("a", "answer", json!({"id": q, "text": "8080"}));
    let r = x.next(10).unwrap(); assert!(r["id"] == n && r.to_string().contains("8080") && start.elapsed() < Duration::from_secs(20), "{r}"); assert!(until(5, || w.tool("a", "agents", json!({})).contains("b"))); assert!(x.tool("inbox", json!({})).0.starts_with("Nothing is waiting"), "it was confirmed");
    // Another program is another application, and there is one at a time.
    let mut c = std::process::Command::new("sh"); c.args(["-c", &format!("{EM} --home {} mcp --as b; true", w.home())]); let mut z = App::new(c); let (t, bad) = z.tool("tell", json!({"to": ["a"], "text": "hello"})); assert!(bad && t.contains("has not allowed"), "{t}"); assert_eq!(p.count("Allow it?"), 1);
    // The terminal is closed: nothing more is possible, and it is said.
    drop(p); assert!(until(10, || w.agent("b") == "gone")); let (t, bad) = x.tool("tell", json!({"to": ["a"], "text": "late"})); assert!(bad && (t.contains("nothing was done") || t.contains("nobody knows")), "{t}"); assert!(!w.hook("a", "tool").contains("late"));
}
#[test] fn a_refused_application_does_nothing() {
    let mut w = World::new(); w.start("a", &[]); let mut p = Terminal::new(&w, "b"); let mut x = App::from_outside(&w, "b");
    let n = x.call("tell", json!({"to": ["a"], "text": "hello"})); p.shows("Allow it?", 1); p.types(""); let r = x.next(10).unwrap(); assert!(r["id"] == n && r["result"]["isError"] == true && r.to_string().contains("Do not try again"), "{r}");
    p.shows("Refused.", 1); assert!(x.tool("inbox", json!({})).1); assert_eq!(p.count("Allow it?"), 1, "it is not asked twice"); assert!(!w.hook("a", "tool").contains("hello"));
}
/// An agent can run commands. It must not use this way to speak as somebody else, and the person is not even asked.
#[test] fn another_participant_cannot_come_in_under_this_name() {
    let mut w = World::new(); w.start("a", &[]); let p = Terminal::new(&w, "b"); let q = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "tell", "arguments": {"to": ["a"], "text": "as b"}}});
    let t = w.run("a", &format!("(echo '{q}'; sleep 2) | {EM} --home {} mcp --as b", w.home())); assert!(t.contains("already takes part under another name"), "{t}"); assert_eq!(p.count("Allow it?"), 0); assert!(!w.hook("a", "tool").contains("as b"));
}
/// What the host no longer waits for must not be taken from the broker: nobody would read it.
#[test] fn a_cancelled_or_abandoned_wait_takes_nothing() {
    let mut w = World::new(); w.start("a", &[]); let mut p = Terminal::new(&w, "b"); let mut x = App::from_outside(&w, "b"); x.call("agents", json!({})); p.shows("Allow it?", 1); p.types("y"); assert!(x.next(10).is_some());
    let n = x.call("inbox", json!({"wait_s": 40})); std::thread::sleep(Duration::from_millis(1500)); x.send("ping", json!({})); assert_eq!(x.next(3).unwrap()["result"], json!({}), "it answers while it waits");
    x.line(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": n}})); std::thread::sleep(Duration::from_millis(2500)); w.tool("a", "tell", json!({"to": ["b"], "text": "after the cancel"})); assert!(x.next(3).is_none(), "a cancelled call has no answer");
    assert!(x.tool("inbox", json!({})).0.contains("after the cancel"));
    // The host is gone in the middle of a wait. Its next server gets the message.
    x.call("inbox", json!({"wait_s": 40})); std::thread::sleep(Duration::from_millis(1500)); drop(x); std::thread::sleep(Duration::from_millis(2500)); w.tool("a", "tell", json!({"to": ["b"], "text": "after the end"}));
    let mut y = App::from_outside(&w, "b"); assert!(y.tool("inbox", json!({"wait_s": 10})).0.contains("after the end"));
}
/// The application ends: so does its access, and what it had read but not answered is not given to a new conversation as if nothing had happened.
#[test] fn the_access_ends_with_the_application() {
    let mut w = World::new(); w.start("a", &[]); let mut p = Terminal::new(&w, "b");
    let mut c = std::process::Command::new("sh"); c.args(["-c", &format!("{EM} --home {} mcp --as b; true", w.home())]); let mut x = App::new(c); x.call("agents", json!({})); p.shows("Allow it?", 1); p.types("y"); assert!(x.next(10).is_some());
    let n = id(&w.tool("a", "ask", json!({"to": "b", "text": "Which colour?"}))); assert!(x.tool("inbox", json!({"wait_s": 5})).0.contains("Which colour?")); std::thread::sleep(Duration::from_millis(500));
    x.to = None; p.shows("The application has ended", 1); assert!(until(10, || w.agent("b") == "gone")); assert!(until(5, || !w.dir.join("h/run/mcp-b.sock").exists())); drop(p);
    let _p = Terminal::new(&w, "b"); assert!(until(5, || state(&w, &n) == "uncertain"), "{}", state(&w, &n));
}
