//! The real programs in a folder of their own, with stand-ins for the hosts. Each file of tests uses a part of it.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::{path::PathBuf, process::{Child, Command, Stdio}, time::{Duration, Instant}};
pub const EM: &str = env!("CARGO_BIN_EXE_em");
pub struct World { pub dir: PathBuf, kids: Vec<Child>, /** Variables for every program that is started. */ pub vars: Vec<(&'static str, PathBuf)> }
/// Passes lines on to a socket. On Linux it has to be told to end its side when there are no more: `nc` of OpenBSD.
pub const NC: &str = if cfg!(target_os = "linux") { "nc -N -U" } else { "nc -U" };
/// Our program in a terminal of its own, which the system's `script` provides. It takes the command in another form on Linux.
pub fn in_terminal(args: &[&str]) -> Command {
    terminal_for(EM, args)
}
fn terminal_for(program: &str, args: &[&str]) -> Command {
    let mut c = Command::new("script");
    if cfg!(target_os = "linux") {
        let q = |a: &&str| format!("'{}'", a.replace('\'', "'\\''"));
        c.args([
            "-q",
            "-e",
            "-c",
            &format!(
                "exec {} {}",
                q(&program),
                args.iter().map(q).collect::<Vec<_>>().join(" ")
            ),
            "/dev/null",
        ]);
    } else {
        c.args(["-q", "/dev/null", program]).args(args);
    }
    c
}
impl World {
    pub fn new() -> World {
        Self::with_codex_server("codex_stand_in")
    }
    pub fn with_codex_server(server: &str) -> World {
        use std::os::unix::fs::PermissionsExt;
        // A folder in memory shows our program and not a busy disk. The path has to be short, for the socket.
        let dir = PathBuf::from(std::env::var("EM_TEST_DIR").unwrap_or("/tmp".into())).join(em_protocol::new_id("emt")); std::fs::create_dir_all(dir.join("bin")).unwrap(); std::fs::create_dir_all(dir.join("proj")).unwrap();
        // The stand-in runs commands from a pipe, as the host would run hooks and tools.
        let stand_in = "#!/bin/sh\necho \"$@\" >> \"$AGENT.args\"\necho $PPID > \"$AGENT.em\"\nwhile :; do while read -r l; do eval \"$l\"; done < \"$AGENT.do\"; done\n";
        for host in ["claude", "agy", "pi"] {
            let f = dir.join("bin").join(host); std::fs::write(&f, stand_in).unwrap();
            std::fs::set_permissions(&f, PermissionsExt::from_mode(0o755)).unwrap();
        }
        // Codex is two programs: its server, played by `codex_stand_in` below, and the terminal interface.
        let f = dir.join("bin/codex"); std::fs::write(&f, format!("#!/bin/sh\necho \"$@\" >> \"$AGENT.args\"\nif [ \"$1\" = app-server ]; then CODEX_STAND_IN=\"${{3#unix://}}\" exec '{}' {server} --exact --nocapture; fi\necho $PPID > \"$AGENT.em\"\nwhile :; do while read -r l; do eval \"$l\"; done < \"$AGENT.do\"; done\n", std::env::current_exe().unwrap().display())).unwrap();
        std::fs::set_permissions(&f, PermissionsExt::from_mode(0o755)).unwrap(); std::fs::create_dir_all(dir.join("person")).unwrap();
        World { dir, kids: vec![], vars: vec![] }
    }
    pub fn home(&self) -> String { self.dir.join("h").display().to_string() }
    pub fn file(&self, n: &str) -> PathBuf { self.dir.join(n) }
    /// `script` provides the terminal that opening a session requires.
    pub fn start(&mut self, name: &str, more: &[&str]) { self.launch("claude", name, more); self.hook(name, "start"); }
    pub fn launch(&mut self, host: &str, name: &str, more: &[&str]) {
        self.launch_with(EM, host, name, more);
    }
    pub fn launch_with(&mut self, program: &str, host: &str, name: &str, more: &[&str]) {
        // A pipe of its own for each start: a killed predecessor that is still ending must not read the commands of this one.
        let p = self.file(&format!("{name}.do"));
        let _ = std::fs::remove_file(&p);
        assert!(Command::new("mkfifo").arg(&p).status().unwrap().success());
        let _ = std::fs::remove_file(self.file(&format!("{name}.em")));
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        self.kids.push(
            terminal_for(
                program,
                &[&["--home", &self.home(), "run", host, "--name", name], more].concat(),
            )
            .env("PATH", path)
            .env("HOME", self.dir.join("person"))
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("PI_CODING_AGENT_DIR")
            .env_remove("PI_CODING_AGENT_SESSION_DIR")
            .env("AGENT", self.file(name))
            .envs(self.vars.iter().cloned())
            .current_dir(self.dir.join("proj"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
        );
        assert!(
            until(10, || self.file(&format!("{name}.em")).exists()),
            "{name} did not start"
        );
    }
    pub fn run(&self, name: &str, cmd: &str) -> String {
        let id = em_protocol::new_id("r"); let out = self.file(&id);
        std::fs::write(self.file(&format!("{name}.do")), format!("({cmd}) > {0}.t 2>&1; mv {0}.t {0}\n", out.display())).unwrap();
        assert!(until(10, || out.exists()), "no result: {cmd}"); std::fs::read_to_string(out).unwrap()
    }
    pub fn hook(&self, name: &str, event: &str) -> String { self.hook_on(name, "claude", event, json!({})) }
    pub fn hook_on(&self, name: &str, host: &str, event: &str, payload: Value) -> String {
        let f = self.file(&em_protocol::new_id("hi")); std::fs::write(&f, payload.to_string()).unwrap();
        self.run(name, &format!("{EM} --home {} hook {host} {event} < {}", self.home(), f.display()))
    }
    pub fn tool(&self, name: &str, tool: &str, args: Value) -> String {
        let q = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
        let r: Value = serde_json::from_str(&self.run(name, &format!("echo '{q}' | {EM} --home {} mcp --page 24000", self.home()))).unwrap(); r["result"]["content"][0]["text"].as_str().unwrap().into()
    }
    /// Several calls to one process, as in one conversation of a real host.
    pub fn tools(&self, name: &str, calls: &[(&str, Value)]) -> Vec<String> {
        let q: Vec<String> = calls.iter().map(|(tool, args)| format!("'{}'", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}}))).collect();
        self.run(name, &format!("printf '%s\\n' {} | {EM} --home {} mcp --page 24000", q.join(" "), self.home())).lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["result"]["content"][0]["text"].as_str().unwrap().into()).collect()
    }
    pub fn status(&self) -> Value { serde_json::from_slice(&Command::new(EM).args(["--home", &self.home(), "status", "--all", "--json"]).envs(self.vars.iter().cloned()).output().unwrap().stdout).unwrap_or_default() }
    pub fn agent(&self, name: &str) -> String { self.status()["agents"].as_array().unwrap().iter().find(|a| a["name"] == name).map(|a| a["state"].as_str().unwrap().into()).unwrap_or_default() }
    pub fn launcher(&self, name: &str) -> i32 { std::fs::read_to_string(self.file(&format!("{name}.em"))).unwrap().trim().parse().unwrap() }
    pub fn broker(&self) -> i32 { std::fs::read_to_string(self.dir.join("h/broker.pid")).unwrap().parse().unwrap() }
}
impl Drop for World { fn drop(&mut self) {
    for n in ["a", "b", "c", "d"] { if let Ok(p) = std::fs::read_to_string(self.file(&format!("{n}.em"))) { unsafe { libc::kill(p.trim().parse().unwrap(), libc::SIGTERM); } } }
    for k in &mut self.kids { let _ = k.kill(); let _ = k.wait(); }
    if self.dir.join("h/broker.pid").exists() { unsafe { libc::kill(self.broker(), libc::SIGTERM); } }
    let _ = std::fs::remove_dir_all(&self.dir);
} }
pub fn until(s: u64, mut f: impl FnMut() -> bool) -> bool { let t = Instant::now(); while t.elapsed() < Duration::from_secs(s) { if f() { return true; } std::thread::sleep(Duration::from_millis(50)); } false }
pub fn id(s: &str) -> String { s.split('.').next().unwrap().into() }

