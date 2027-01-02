//! What an adapter took from the broker and could not hand over whole. It waits here, unconfirmed, until the agent has
//! read all of it: a part is not the whole, so only the last part of a message confirms it. The broker does not know about this; if the
//! file is lost, the claim runs out and the message is given again.
use crate::{Client, private_dir, private_file, taken::Taken};
use em_clock::Since;
use em_protocol::LEASE;
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write, path::PathBuf, time::Duration};

pub struct Held {
    file: PathBuf,
    /// When this was taken: which start of the computer, and how much time had passed in it. The time of day can be set.
    taken: (String, f64),
    pub text: String,
    /// The messages in the text, in order, each apart from the next by an empty line.
    items: Vec<Piece>,
    /// The requests in the text, and how often the person had retried each when it was taken.
    requests: BTreeMap<String, usize>,
    /// How much of the text, in bytes, the agent has been given.
    pub read: usize,
    /// The agent was reminded and has not read on since.
    pub reminded: bool,
}
/// `end`: in the text, in bytes. `left`: the milliseconds after the taking in which it has to begin. `done`: nothing more is to be confirmed.
struct Piece { end: usize, receipt: Value, left: Option<u64>, done: bool }
/// The messages in a text: their ids, and whether each is a request. A peer cannot write such a line; the broker escapes it.
fn messages(text: &str) -> Vec<(&str, bool)> {
    text.split("<peer_message id=\"").skip(1).filter_map(|t| { let (id, rest) = t.split_once('"')?; let line = rest.split('>').next()?; Some((id, line.contains(" kind=\"ask\"") || line.contains(" kind=\"task\""))) }).collect()
}
impl Held {
    /// How long ago this was taken. If the computer has restarted, nobody knows, and the claim is over in any case.
    fn age(&self) -> f64 {
        let then = Duration::try_from_secs_f64(self.taken.1).unwrap_or(Duration::MAX);
        match em_clock::since(&self.taken.0, then, &em_clock::boot(), em_clock::elapsed()) { Since::Same(d) | Since::Unknown(d) => d.as_secs_f64(), Since::Restarted(_) => f64::INFINITY }
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let new = self.file.with_extension(format!("held-{}", std::process::id()));
        private_file(&new, false)?.write_all(json!({"taken": self.taken, "text": self.text, "items": self.items.iter().map(|i| json!([i.end, i.receipt, i.left, i.done])).collect::<Vec<_>>(), "requests": self.requests, "read": self.read, "reminded": self.reminded}).to_string().as_bytes())?;
        Ok(std::fs::rename(&new, &self.file)?)
    }
    /// Confirms every message that has been read to its end.
    pub fn confirm(&mut self, c: &Client) -> anyhow::Result<()> {
        let read = self.read; let n = self.items.iter().filter(|i| i.end <= read && !i.done).count(); if n == 0 { return Ok(()); }
        c.confirm(&self.items.iter().filter(|i| i.end <= read && !i.done).map(|i| i.receipt.clone()).collect(), Duration::from_secs(5))?;
        for i in &mut self.items { i.done |= i.end <= read; } self.save()
    }
    /// Leaves out every message that has not begun and whose time is over, and gives it back. What has begun is shown to its end.
    pub fn in_time(&mut self, c: &Client) -> anyhow::Result<bool> {
        let age = self.age(); let (mut n, mut late) = (0, vec![]);
        while n < self.items.len() {
            let start = if n == 0 { 0 } else { self.items[n - 1].end + 2 }; let i = &self.items[n];
            if i.done || start < self.read || i.left.is_none_or(|l| age < l as f64 / 1000.0) { n += 1; continue; }
            let i = self.items.remove(n); late.push(i.receipt);
            let cut = if n == 0 { 0..(i.end + 2).min(self.text.len()) } else { start - 2..i.end };
            self.text.replace_range(cut.clone(), ""); self.read = self.read.min(cut.start); for x in &mut self.items[n..] { x.end -= cut.len(); }
        }
        if late.is_empty() { return Ok(false); }
        c.release(&late.into(), Duration::from_secs(5)); self.save()?; Ok(true)
    }
    pub fn drop(self) { let _ = std::fs::remove_file(&self.file); }
    /// Has a request in the text been closed, gone to the person, or been given out anew since this was taken? Then none of it
    /// may be shown any more, and the broker says what holds now. If other messages came with it, waits until they are free.
    pub fn outdated(&self, c: &Client) -> anyhow::Result<bool> {
        if self.requests.is_empty() { return Ok(false); }
        let live = c.live(Duration::from_secs(5))?; let gone = self.requests.iter().filter(|(id, n)| live.get(*id) != Some(n)).count(); if gone == 0 { return Ok(false); }
        let claims = self.items.iter().any(|i| !i.done); let age = self.age();
        if claims && messages(&self.text).len() > gone && (0.0..LEASE as f64).contains(&age) { em_clock::sleep(Duration::from_secs_f64(LEASE as f64 - age + 0.05)); }
        Ok(true)
    }
    /// True while the claim is surely ours. Otherwise waits, if need be, until the broker gives the message again: what it
    /// gives then is what holds now, without a request that has been closed. The broker counts whole seconds.
    pub fn fresh(&self) -> bool {
        let age = self.age(); if (0.0..LEASE as f64 - 1.2).contains(&age) { return true; }
        if (0.0..LEASE as f64).contains(&age) { em_clock::sleep(Duration::from_secs_f64(LEASE as f64 - age + 0.05)); }
        false
    }
}
impl Client {
    fn held_file(&self, name: &str) -> PathBuf { self.home.join("run").join(format!("{name}.held")) }
    fn me(&self, limit: Duration) -> anyhow::Result<String> {
        self.call_in("participants.list", Value::Null, limit)?.as_array().into_iter().flatten().find(|a| a["you"] == true).and_then(|a| a["name"].as_str()).map(String::from).ok_or_else(|| anyhow::anyhow!("not an agent"))
    }
    /// The requests that an agent may still work on, and how often the person has retried each.
    fn live(&self, limit: Duration) -> anyhow::Result<BTreeMap<String, usize>> {
        Ok(self.call_in("requests.list", json!({}), limit)?.as_array().into_iter().flatten().filter(|r| r["state"] == "open" || r["state"] == "accepted")
            .filter_map(|r| Some((r["id"].as_str()?.to_string(), r["history"].as_array().map(|events| events.iter().filter(|e| e["event"] == "retried").count()).or_else(|| usize::try_from(r["attempt"].as_u64()?.checked_sub(1)?).ok())?))).collect())
    }
    /// What this agent has not read to its end. Costs no call while nobody holds anything.
    pub fn held(&self, limit: Duration) -> anyhow::Result<Option<Held>> {
        if !std::fs::read_dir(self.home.join("run")).is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "held"))) { return Ok(None); }
        let file = self.held_file(&self.me(limit)?); let Ok(s) = std::fs::read_to_string(&file) else { return Ok(None) };
        let v: Value = serde_json::from_str(&s).unwrap_or_default(); let (text, read) = (v["text"].as_str().unwrap_or("").to_string(), v["read"].as_u64().unwrap_or(0) as usize);
        // Not readable: as if it were lost.
        let items: Vec<Piece> = v["items"].as_array().into_iter().flatten().filter_map(|i| Some(Piece { end: i[0].as_u64()? as usize, receipt: i[1].clone(), left: i[2].as_u64(), done: i[3] == true })).collect();
        if text.is_empty() || items.last().is_none_or(|i| i.end != text.len()) || !text.is_char_boundary(read) { let _ = std::fs::remove_file(&file); return Ok(None); }
        Ok(Some(Held { file, taken: serde_json::from_value(v["taken"].clone()).unwrap_or((String::new(), f64::MAX)), text, items, requests: serde_json::from_value(v["requests"].clone()).unwrap_or_default(), read, reminded: v["reminded"] == true }))
    }
    /// Keeps what was just taken.
    pub fn hold(&self, t: &Taken, reminded: bool, limit: Duration) -> anyhow::Result<Held> {
        let text = &t.text(); let mut end = 0; let items = t.items.iter().map(|i| { end += i.text.len() + 2; Piece { end: end - 2, receipt: i.receipt.clone().unwrap_or_default(), left: i.left.map(|l| l.as_millis() as u64), done: i.receipt.is_none() } }).collect();
        private_dir(&self.home.join("run"))?;
        let live = self.live(limit)?; let requests = messages(text).into_iter().filter(|m| m.1).map(|(id, _)| (id.to_string(), live.get(id).copied().unwrap_or(0))).collect();
        let h = Held { file: self.held_file(&self.me(limit)?), taken: (em_clock::boot(), t.at.as_secs_f64()), text: text.clone(), items, requests, read: 0, reminded }; h.save()?; Ok(h)
    }
    /// These were handed over whole in another way.
    pub fn given(&self, receipt: &Value, limit: Duration) {
        let now: Vec<_> = receipt.as_array().into_iter().flatten().filter_map(|x| x[0].as_i64()).collect();
        if let Ok(Some(h)) = self.held(limit) && h.items.iter().any(|i| i.receipt[0].as_i64().is_some_and(|s| now.contains(&s))) { h.drop(); }
    }
    /// A new session has taken over the name. What its predecessor held was never delivered; the broker gives it again.
    pub(crate) fn forget_held(&self, name: &str) { let _ = std::fs::remove_file(self.held_file(name)); }
}
