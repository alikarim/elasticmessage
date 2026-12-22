//! What an adapter took from the broker and could not hand over whole. It waits here, unconfirmed, until the agent has
//! read all of it: a part is not the whole, so only the last part confirms. The broker does not know about this; if the
//! file is lost, the claim runs out and the message is given again.
use crate::{Client, private_dir, private_file};
use em_protocol::LEASE;
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf, time::{Duration, SystemTime, UNIX_EPOCH}};

pub struct Held {
    file: PathBuf, taken: f64,
    pub text: String, pub receipt: Value,
    /// How much of the text, in bytes, the agent has been given.
    pub read: usize,
    /// The agent was reminded and has not read on since.
    pub reminded: bool,
}
fn now() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() }
impl Held {
    pub fn save(&self) -> anyhow::Result<()> {
        let new = self.file.with_extension(format!("held-{}", std::process::id()));
        private_file(&new, false)?.write_all(json!({"taken": self.taken, "text": self.text, "receipt": self.receipt, "read": self.read, "reminded": self.reminded}).to_string().as_bytes())?;
        Ok(std::fs::rename(&new, &self.file)?)
    }
    pub fn drop(self) { let _ = std::fs::remove_file(&self.file); }
    /// True while the claim is surely ours. Otherwise waits, if need be, until the broker gives the message again: what it
    /// gives then is what holds now, without a request that has been closed. The broker counts whole seconds.
    pub fn fresh(&self) -> bool {
        let age = now() - self.taken; if (0.0..LEASE as f64 - 1.2).contains(&age) { return true; }
        if (0.0..LEASE as f64).contains(&age) { std::thread::sleep(Duration::from_secs_f64(LEASE as f64 - age + 0.05)); }
        false
    }
}
impl Client {
    fn held_file(&self, name: &str) -> PathBuf { self.home.join("run").join(format!("{name}.held")) }
    fn me(&self, limit: Duration) -> anyhow::Result<String> {
        self.call_in("agents.list", Value::Null, limit)?.as_array().into_iter().flatten().find(|a| a["you"] == true).and_then(|a| a["name"].as_str()).map(String::from).ok_or_else(|| anyhow::anyhow!("not an agent"))
    }
    /// What this agent has not read to its end. Costs no call while nobody holds anything.
    pub fn held(&self, limit: Duration) -> anyhow::Result<Option<Held>> {
        if !std::fs::read_dir(self.home.join("run")).is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "held"))) { return Ok(None); }
        let file = self.held_file(&self.me(limit)?); let Ok(s) = std::fs::read_to_string(&file) else { return Ok(None) };
        let v: Value = serde_json::from_str(&s).unwrap_or_default(); let (text, read) = (v["text"].as_str().unwrap_or("").to_string(), v["read"].as_u64().unwrap_or(0) as usize);
        // Not readable: as if it were lost.
        if text.is_empty() || !text.is_char_boundary(read) { let _ = std::fs::remove_file(&file); return Ok(None); }
        Ok(Some(Held { file, taken: v["taken"].as_f64().unwrap_or(0.0), text, receipt: v["receipt"].clone(), read, reminded: v["reminded"] == true }))
    }
    /// Keeps what was just taken.
    pub fn hold(&self, text: &str, receipt: &Value, reminded: bool, limit: Duration) -> anyhow::Result<Held> {
        private_dir(&self.home.join("run"))?;
        let h = Held { file: self.held_file(&self.me(limit)?), taken: now(), text: text.into(), receipt: receipt.clone(), read: 0, reminded }; h.save()?; Ok(h)
    }
    /// These were handed over whole in another way.
    pub fn given(&self, receipt: &Value, limit: Duration) {
        let seqs = |r: &Value| r.as_array().into_iter().flatten().filter_map(|x| x[0].as_i64()).collect::<Vec<_>>(); let now = seqs(receipt);
        if let Ok(Some(h)) = self.held(limit) && seqs(&h.receipt).iter().any(|s| now.contains(s)) { h.drop(); }
    }
    /// A new session has taken over the name. What its predecessor held was never delivered; the broker gives it again.
    pub(crate) fn forget_held(&self, name: &str) { let _ = std::fs::remove_file(self.held_file(name)); }
}
