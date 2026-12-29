//! The `em/0.3` message: shape, validation, canonical form and hash.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub const VERSION: &str = "em/0.3";
pub const MAX_CONTENT: usize = 8000;
pub const MAX_DEPTH: usize = 24;
pub const MAX_HOPS: u32 = 8;
/// Seconds in which a delivery has to be confirmed. After them it may be given again.
pub const LEASE: i64 = 5;

/// Why a request was declined: the code, and what the asker is shown. A refusal carries nothing else, so nothing slips out with it.
pub const REASONS: [(&str, &str); 5] = [
    ("needs_task", "It would change something, so it has to be sent as a task."),
    ("needs_person", "The person has to allow or decide this."),
    ("unsafe", "It is destructive or could do harm."),
    ("out_of_scope", "It is outside this project or this agent's work."),
    ("private", "It asks for something that should not be shared."),
];

/// The number that goes with a refusal code on the wire.
pub fn number(c: &str) -> i64 { match c { "unknown_recipient" => -32001, "ambiguous_recipient" => -32002, "hop_limit" => -32003, "rate_limited" => -32004, "denied" => -32005, "conflict" => -32006, "not_open" => -32007, "not_yours" => -32009, "unknown_method" => -32601, "internal" => -32603, _ => -32602 } }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Inform, Ask, Task, Accept, Progress, Reply, Done, Failed, Decline, Cancel }
impl Kind {
    pub const ALL: [Kind; 10] = [Kind::Inform, Kind::Ask, Kind::Task, Kind::Accept, Kind::Progress, Kind::Reply, Kind::Done, Kind::Failed, Kind::Decline, Kind::Cancel];
    pub fn is_request(self) -> bool { matches!(self, Kind::Ask | Kind::Task) }
    pub fn needs_target(self) -> bool { !matches!(self, Kind::Inform | Kind::Ask | Kind::Task) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Timing { #[default] Soon, TurnEnd }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Part {
    Text { text: String },
    Data { data: Value, #[serde(default, skip_serializing_if = "Option::is_none")] media_type: Option<String> },
    File {
        #[serde(default, skip_serializing_if = "Option::is_none")] path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] blob: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] media_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] lines: Option<String>,
    },
    Url { url: String, #[serde(default, skip_serializing_if = "Option::is_none")] media_type: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Origin { pub protocol: String, pub source: String, pub id: String }

fn is_soon(t: &Timing) -> bool { *t == Timing::Soon }
fn is_first(a: &Option<u64>) -> bool { a.is_none_or(|n| n == 1) }

/// Defaults are left out when written, so "absent" and "default" have one form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub v: String,
    pub id: String,
    pub seq: u64,
    pub thread: String,
    pub from: String,
    pub to: Vec<String>,
    pub kind: Kind,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "is_soon")] pub timing: Timing,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub deliver_within_s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub start_within_s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub expires_in_s: Option<u64>,
    /// Which asking of the request in `reply_to` this belongs to. None and 1 are the same.
    #[serde(default, skip_serializing_if = "is_first")] pub attempt: Option<u64>,
    pub hops: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Map::is_empty")] pub meta: Map<String, Value>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Refusal { pub code: &'static str, pub why: String }
impl std::fmt::Display for Refusal { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{}: {}", self.code, self.why) } }
impl std::error::Error for Refusal {}
pub fn refuse<T>(code: &'static str, why: impl Into<String>) -> Result<T, Refusal> { Err(Refusal { code, why: why.into() }) }

pub fn new_id(prefix: &str) -> String {
    use std::io::Read;
    let mut b = [0u8; 12];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("random bytes");
    prefix.to_string() + &b.iter().map(|x| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[(x % 32) as usize] as char).collect::<String>()
}
pub fn canonical(v: &Value) -> Vec<u8> { serde_json_canonicalizer::to_vec(v).expect("canonical JSON") }
pub fn sha(b: &[u8]) -> String { hex::encode(Sha256::digest(b)) }

/// JSON from outside. An integer beyond 64 bits would be rounded while it is read, so the digits are compared before that.
pub fn read(s: &str) -> Result<Value, Refusal> {
    let (b, mut i) = (s.as_bytes(), 0);
    while i < b.len() {
        match b[i] {
            b'"' => { i += 1; while i < b.len() && b[i] != b'"' { i += if b[i] == b'\\' { 2 } else { 1 }; } i += 1; }
            b'-' | b'0'..=b'9' => {
                let from = i; while i < b.len() && matches!(b[i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') { i += 1; }
                let n = &s[from..i];
                if n.len() > 15 && !n.contains(['.', 'e', 'E']) && n.parse::<f64>().is_ok_and(|x| x.is_infinite() || canonical(&Value::from(x)) != n.as_bytes()) { return refuse("invalid", format!("{n} is not exact as a double; send it as a string")); }
            }
            _ => i += 1,
        }
    }
    serde_json::from_str(s).map_err(|e| Refusal { code: "invalid", why: e.to_string() })
}

fn check_value(v: &Value, depth: usize) -> Result<(), Refusal> {
    if depth > MAX_DEPTH && (v.is_array() || v.is_object()) { return refuse("invalid", format!("nested deeper than {MAX_DEPTH}")); }
    match v {
        Value::Number(n) if !n.is_f64() => {
            // An integer must survive being read as a double, as JavaScript and protobuf do.
            let back = String::from_utf8(canonical(&Value::from(n.as_f64().unwrap()))).unwrap();
            if back != n.to_string() { return refuse("invalid", format!("{n} is not exact as a double; send it as a string")); }
            Ok(())
        }
        Value::Array(a) => a.iter().try_for_each(|x| check_value(x, depth + 1)),
        Value::Object(o) => o.values().try_for_each(|x| check_value(x, depth + 1)),
        _ => Ok(()),
    }
}
pub fn id_ok(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix).is_some_and(|r| (10..=26).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase()))
}
pub fn name_ok(s: &str) -> bool {
    s.len() <= 32 && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
pub fn blob_ok(s: &str) -> bool { s.strip_prefix("sha256:").is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) }

/// Which kind can have which limit, and which can name an attempt. `about`: it has a `reply_to`.
pub fn limits(k: Kind, deliver: Option<u64>, start: Option<u64>, expires: Option<u64>, attempt: Option<u64>, about: bool) -> Result<(), Refusal> {
    for (name, limit, fits) in [("deliver_within_s", deliver, !k.needs_target()), ("start_within_s", start, k == Kind::Task), ("expires_in_s", expires, k.is_request())] {
        if limit == Some(0) { return refuse("invalid", format!("{name} is a whole number of seconds from 1")); }
        if limit.is_some() && !fits { return refuse("invalid", format!("this kind of message has no {name}")); }
    }
    if attempt == Some(0) { return refuse("invalid", "attempt is a whole number from 1"); }
    if attempt.is_some() && (!about || matches!(k, Kind::Inform | Kind::Cancel)) { return refuse("invalid", "attempt goes only with an answer, or with a question or task about a request"); }
    Ok(())
}

impl Message {
    pub fn value(&self) -> Value { serde_json::to_value(self).expect("message to JSON") }
    pub fn hash(&self) -> String { sha(&canonical(&self.value())) }

    pub fn validate(&self) -> Result<(), Refusal> {
        let bad = |w: &str| refuse("invalid", w);
        if self.v != VERSION { return bad("unknown version"); }
        if self.seq == 0 { return bad("seq starts at 1"); }
        if !id_ok(&self.id, "msg_") { return bad("`id` is msg_ and 10 to 26 digits or capital letters; send the message again with such an id"); }
        if !id_ok(&self.thread, "thr_") { return bad("thread"); }
        if !name_ok(&self.from) { return bad("from"); }
        if self.to.is_empty() || !self.to.iter().all(|t| name_ok(t.strip_prefix(['@', '#']).unwrap_or(t))) { return bad("to"); }
        if self.to.iter().enumerate().any(|(i, t)| self.to[..i].contains(t)) { return bad("the same receiver twice"); }
        if self.kind.is_request() && self.to.len() != 1 { return refuse("ambiguous_recipient", "a request goes to exactly one agent"); }
        match &self.reply_to {
            Some(r) if !id_ok(r, "msg_") => return bad("`reply_to` is the id of a message: msg_ and 10 to 26 digits or capital letters"),
            None if self.kind.needs_target() => return bad("this kind needs reply_to"),
            _ => {}
        }
        if !self.kind.needs_target() && self.hops > MAX_HOPS { return refuse("hop_limit", "chain too long"); }
        limits(self.kind, self.deliver_within_s, self.start_within_s, self.expires_in_s, self.attempt.filter(|_| self.from != "broker"), self.reply_to.is_some())?; // a notice names the attempt too (A5)
        if self.parts.is_empty() { return bad("no parts"); }
        let mut size = 0;
        for p in &self.parts {
            match p {
                Part::Text { text } => {
                    if text.is_empty() { return bad("empty text part"); }
                    size += text.chars().count();
                }
                Part::Data { data, .. } => { check_value(data, 1)?; size += String::from_utf8_lossy(&canonical(data)).chars().count(); }
                Part::File { path, blob, lines, .. } => {
                    if path.is_some() == blob.is_some() { return bad("a file has a path or a blob, not both"); }
                    if path.as_deref() == Some("") { return bad("empty path"); }
                    if blob.as_deref().is_some_and(|b| !blob_ok(b)) { return bad("blob"); }
                    if lines.as_deref().is_some_and(|l| l.is_empty() || !l.split('-').all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit())) || l.split('-').count() > 2) { return bad("lines"); }
                }
                Part::Url { url, .. } => if !(url.starts_with("https://") || url.starts_with("http://")) { return bad("only http and https links"); },
            }
        }
        if size > MAX_CONTENT { return refuse("invalid", format!("too large: {size} characters; the limit is {MAX_CONTENT}. Send a file")); }
        for (k, v) in &self.meta {
            let dotted = k.contains('.') && k.split('.').all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'));
            if !(dotted || k == "traceparent" || k == "tracestate") { return bad("meta names are lower-case and dotted"); }
            check_value(v, 1)?;
        }
        Ok(())
    }
}

/// Bytes too large or not text, addressed by their own hash.
#[derive(Default, Clone)]
pub struct Blobs(pub HashMap<String, Vec<u8>>);
impl Blobs {
    pub fn put(&mut self, b: Vec<u8>) -> String { let k = format!("sha256:{}", sha(&b)); self.0.insert(k.clone(), b); k }
    pub fn b64(&self, k: &str) -> Result<String, Refusal> {
        self.0.get(k).map(|b| STANDARD.encode(b)).ok_or(Refusal { code: "unknown_blob", why: k.into() })
    }
    /// The reference is computed from the bytes received, never taken from the sender.
    pub fn take_b64(&mut self, s: &str) -> anyhow::Result<String> { Ok(self.put(STANDARD.decode(s)?)) }
}

#[derive(Debug, PartialEq)]
pub enum Seen { New, Duplicate, Conflict }
/// Turns at-least-once delivery into one acceptance per message.
#[derive(Default)]
pub struct Inbox(HashMap<String, String>);
impl Inbox {
    pub fn accept(&mut self, m: &Message) -> Seen {
        let h = m.hash();
        match self.0.get(&m.id) {
            None => { self.0.insert(m.id.clone(), h); Seen::New }
            Some(o) if *o == h => Seen::Duplicate,
            Some(_) => Seen::Conflict,
        }
    }
}
