//! One call, one connection. Hooks run on every tool call, so nothing here waits longer than asked.
use em_protocol::VERSION;
use serde_json::{Value, json};
use std::{io::{BufRead, BufReader, Write}, os::unix::{fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt}, net::UnixStream, process::CommandExt}, path::{Path, PathBuf}, process::{Command, Stdio}, time::Duration};

/// What the broker and its helpers write is for its owner only, also if an earlier version left it open to others.
pub fn private_dir(p: &Path) -> std::io::Result<()> { std::fs::DirBuilder::new().recursive(true).mode(0o700).create(p)?; std::fs::set_permissions(p, PermissionsExt::from_mode(0o700)) }
pub fn private_file(p: &Path, append: bool) -> std::io::Result<std::fs::File> {
    let f = std::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).mode(0o600).open(p)?;
    f.set_permissions(PermissionsExt::from_mode(0o600))?; Ok(f)
}

#[derive(Clone)]
pub struct Client { pub home: PathBuf }
impl Client {
    pub fn call_in(&self, method: &str, params: Value, limit: Duration) -> anyhow::Result<Value> {
        let mut s = UnixStream::connect(self.home.join("broker.sock"))?;
        s.set_read_timeout(Some(limit))?; s.set_write_timeout(Some(limit))?;
        s.write_all((json!({"v": VERSION, "id": 1, "method": method, "params": params}).to_string() + "\n").as_bytes())?;
        let mut l = String::new(); BufReader::new(s).read_line(&mut l)?;
        let mut a: Value = serde_json::from_str(&l)?;
        if let Some(m) = a["error"]["message"].as_str() { anyhow::bail!("{m}"); }
        Ok(a["result"].take())
    }
    /// Waits for messages, also across a restart of the broker. None when it is over: replaced, or the session or broker is gone.
    pub fn wait(&self, only_idle: bool) -> Option<String> {
        let mut lost = 0;
        while lost < 20 {
            match self.call_in("delivery.wait", json!({"only_idle": only_idle, "seconds": 60}), Duration::from_secs(70)) {
                Ok(r) if r["replaced"] == true => return None,
                Ok(r) => { lost = 0; if let Some(p) = r["pending"].as_str() { return Some(p.into()); } }
                Err(_) => { lost += 1; std::thread::sleep(Duration::from_millis(500)); }
            }
        }
        None
    }
    pub fn call(&self, method: &str, params: Value) -> anyhow::Result<Value> { self.call_in(method, params, Duration::from_secs(5)) }
    /// Starts the broker if none answers. It gets its own session, so closing this terminal does not end it.
    pub fn ensure(&self) -> anyhow::Result<()> {
        let up = || UnixStream::connect(self.home.join("broker.sock")).is_ok();
        if up() { return Ok(()); }
        private_dir(&self.home)?;
        let log = private_file(&self.home.join("broker.log"), true)?;
        let mut c = Command::new(std::env::current_exe()?);
        c.arg("--home").arg(&self.home).arg("broker").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
        unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }); }
        let mut b = c.spawn()?; std::thread::spawn(move || b.wait());
        for _ in 0..60 { if up() { return Ok(()); } std::thread::sleep(Duration::from_millis(50)); }
        anyhow::bail!("the broker did not start; see {}", self.home.join("broker.log").display())
    }
}
pub fn exe(home: &Path) -> anyhow::Result<(String, String)> {
    let e = std::env::current_exe()?; let (e, h) = (e.to_str(), home.to_str());
    match (e, h) { (Some(e), Some(h)) if !e.contains('\'') && !h.contains('\'') => Ok((e.into(), h.into())), _ => anyhow::bail!("paths with quotes are not supported") }
}
