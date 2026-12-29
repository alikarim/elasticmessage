//! Translation between `em` and each protocol's own message shape. Pure functions; no I/O.
//! What a protocol has a field for goes in that field, and only the rest goes in its extension slot.
use em_protocol::*;
use anyhow::{Context, Result, anyhow, bail};
use prost::Message as _;
use serde_json::{Map, Value, json};

pub mod pb { tonic::include_proto!("em.v0"); }

pub const EXT: &str = "https://elasticmessage.com/ext/em/v0.3";
// Early em/0.3 writers used the previous URI. Only the label was wrong.
// Message::validate still checks the payload version on every read.
const LEGACY_EXT: &str = "https://elasticmessage.com/ext/em/v0.2";
#[cfg(test)]
mod a2a_version;
pub const META: &str = "com.elasticmessage/em";
pub type Fields = Map<String, Value>;

/// An official schema: file in tests/official, definition name, and where in the frame it applies.
pub type Official = (&'static str, &'static str, &'static str);

pub trait Codec: Send + Sync {
    fn encode(&self, m: &Message, b: &Blobs) -> Result<Vec<u8>>;
    /// `aware` = the reader knows em's extension. Without it, only native fields come back.
    fn decode(&self, w: &[u8], b: &mut Blobs, aware: bool) -> Result<Fields>;
    fn official(&self) -> Option<Official> { None }
    /// Fields that reach a peer that has never heard of em. None = the frame is em itself.
    fn native(&self) -> Option<&'static [&'static str]> { None }
    fn read(&self, w: &[u8], b: &mut Blobs) -> Result<Message> {
        let m: Message = serde_json::from_value(Value::Object(self.decode(w, b, true)?))?;
        m.validate()?;
        Ok(m)
    }
}

fn rest(m: &Message, native: &[&str]) -> Value {
    let Value::Object(mut o) = m.value() else { unreachable!() };
    for k in native { o.remove(*k); }
    Value::Object(o)
}
fn merge(f: &mut Fields, ext: Option<&Value>) -> Result<()> {
    let e = ext.and_then(Value::as_object).ok_or_else(|| anyhow!("em extension missing"))?;
    for (k, v) in e {
        if f.contains_key(k) { bail!("extension repeats native field {k}"); }
        f.insert(k.clone(), v.clone());
    }
    Ok(())
}
fn s<'a>(v: &'a Value, k: &str) -> Result<&'a str> { v[k].as_str().with_context(|| format!("missing {k}")) }
fn opt(o: &mut Value, k: &str, v: &Option<String>) { if let Some(x) = v { o[k] = json!(x); } }
fn text_of(v: &Value) -> Option<String> { v.as_str().map(String::from) }

// ---------------------------------------------------------------- em itself
pub struct EmJson;
impl Codec for EmJson {
    fn encode(&self, m: &Message, _: &Blobs) -> Result<Vec<u8>> { Ok(serde_json::to_vec(m)?) }
    fn decode(&self, w: &[u8], _: &mut Blobs, _: bool) -> Result<Fields> { Ok(serde_json::from_slice(w)?) }
}

// ---------------------------------------------------------------- content blocks shared by MCP and ACP
pub fn pct(x: &str) -> String {
    x.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
pub fn unpct(x: &str) -> Result<String> {
    let (b, mut out, mut i) = (x.as_bytes(), vec![], 0);
    while i < b.len() {
        if b[i] == b'%' { out.push(u8::from_str_radix(x.get(i + 1..i + 3).context("bad escape")?, 16)?); i += 3 } else { out.push(b[i]); i += 1 }
    }
    Ok(String::from_utf8(out)?)
}
fn frag(l: &Option<String>) -> String { l.as_ref().map(|l| format!("#L{l}")).unwrap_or_default() }
fn block(i: usize, p: &Part, b: &Blobs) -> Result<Value> {
    Ok(match p {
        Part::Text { text } => json!({"type":"text","text":text}),
        Part::Data { data, media_type } => {
            let mut r = json!({"uri":format!("em:data/{i}"),"text":serde_json::to_string(data)?});
            opt(&mut r, "mimeType", media_type);
            json!({"type":"resource","resource":r})
        }
        Part::File { path: Some(p), media_type, lines, .. } => {
            let uri = if p.starts_with('/') { format!("file://{}{}", pct(p), frag(lines)) } else { format!("file:{}{}", pct(p), frag(lines)) };
            let mut o = json!({"type":"resource_link","uri":uri,"name":p});
            opt(&mut o, "mimeType", media_type);
            o
        }
        Part::File { blob, media_type, lines, .. } => {
            let mut r = json!({"uri":format!("em:blob/{i}{}", frag(lines)),"blob":b.b64(blob.as_ref().context("file")?)?});
            opt(&mut r, "mimeType", media_type);
            json!({"type":"resource","resource":r})
        }
        Part::Url { url, media_type } => {
            let mut o = json!({"type":"resource_link","uri":url,"name":url});
            opt(&mut o, "mimeType", media_type);
            o
        }
    })
}
fn unblock(v: &Value, b: &mut Blobs) -> Result<Part> {
    let split = |u: &str| match u.split_once("#L") { Some((a, l)) => (a.to_string(), Some(l.to_string())), None => (u.to_string(), None) };
    Ok(match s(v, "type")? {
        "text" => Part::Text { text: s(v, "text")?.into() },
        "resource" => {
            let r = &v["resource"];
            let (media_type, (_, lines)) = (text_of(&r["mimeType"]), split(s(r, "uri")?));
            match (r["text"].as_str(), r["blob"].as_str()) {
                (Some(t), _) => Part::Data { data: serde_json::from_str(t)?, media_type },
                (_, Some(x)) => Part::File { path: None, blob: Some(b.take_b64(x)?), media_type, lines },
                _ => bail!("empty resource"),
            }
        }
        "resource_link" => {
            let (uri, media_type) = (s(v, "uri")?, text_of(&v["mimeType"]));
            match uri.strip_prefix("file:") {
                Some(r) => { let (p, lines) = split(r.strip_prefix("//").unwrap_or(r)); Part::File { path: Some(unpct(&p)?), blob: None, media_type, lines } }
                None => Part::Url { url: uri.into(), media_type },
            }
        }
        t => bail!("content type {t}"),
    })
}
fn blocks(m: &Message, b: &Blobs) -> Result<Vec<Value>> { m.parts.iter().enumerate().map(|(i, p)| block(i, p, b)).collect() }
fn unblocks(v: &Value, b: &mut Blobs) -> Result<Value> {
    let p: Vec<Part> = v.as_array().context("content")?.iter().map(|x| unblock(x, b)).collect::<Result<_>>()?;
    Ok(serde_json::to_value(p)?)
}

// ---------------------------------------------------------------- MCP: result of the `em_inbox` tool
pub struct Mcp;
impl Codec for Mcp {
    fn official(&self) -> Option<Official> { Some(("mcp.json", "CallToolResult", "/result")) }
    fn native(&self) -> Option<&'static [&'static str]> { Some(&["parts"]) }
    fn encode(&self, m: &Message, b: &Blobs) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&json!({"jsonrpc":"2.0","id":0,"result":{"resultType":"complete","content":blocks(m, b)?,"_meta":{META:rest(m, &["parts"])}}}))?)
    }
    fn decode(&self, w: &[u8], b: &mut Blobs, aware: bool) -> Result<Fields> {
        let v: Value = serde_json::from_slice(w)?;
        let r = &v["result"];
        let mut f = Fields::from_iter([("parts".to_string(), unblocks(&r["content"], b)?)]);
        if aware { merge(&mut f, r["_meta"].get(META))?; }
        Ok(f)
    }
}

// ---------------------------------------------------------------- ACP: session/prompt
pub struct Acp;
impl Codec for Acp {
    fn official(&self) -> Option<Official> { Some(("acp.json", "PromptRequest", "/params")) }
    fn native(&self) -> Option<&'static [&'static str]> { Some(&["parts"]) }
    fn encode(&self, m: &Message, b: &Blobs) -> Result<Vec<u8>> {
        // The link fills in the real session id.
        Ok(serde_json::to_vec(&json!({"jsonrpc":"2.0","id":0,"method":"session/prompt","params":{"sessionId":"","prompt":blocks(m, b)?,"_meta":{META:rest(m, &["parts"])}}}))?)
    }
    fn decode(&self, w: &[u8], b: &mut Blobs, aware: bool) -> Result<Fields> {
        let v: Value = serde_json::from_slice(w)?;
        let p = &v["params"];
        let mut f = Fields::from_iter([("parts".to_string(), unblocks(&p["prompt"], b)?)]);
        if aware { merge(&mut f, p["_meta"].get(META))?; }
        Ok(f)
    }
}

// ---------------------------------------------------------------- A2A 1.0: SendMessage over JSON-RPC
pub struct A2a;
impl Codec for A2a {
    fn read(&self, wire: &[u8], blobs: &mut Blobs) -> Result<Message> {
        let mut fields = self.decode(wire, blobs, true)?;
        // A2A protobuf Struct represents JSON numbers as doubles. Restore only
        // known integer fields where the value is exact, leaving user data alone.
        for key in [
            "seq",
            "hops",
            "attempt",
            "deliver_within_s",
            "start_within_s",
            "expires_in_s",
        ] {
            if let Some(value) = fields.get_mut(key)
                && value.is_f64()
            {
                let n = value.as_f64().context("numeric A2A field")?;
                if n.fract() != 0.0 || !(0.0..9_007_199_254_740_992.0).contains(&n) {
                    bail!("invalid or imprecise A2A integer: {key}");
                }
                *value = json!(n as u64);
            }
        }
        let message: Message = serde_json::from_value(Value::Object(fields))?;
        message.validate()?;
        Ok(message)
    }

    fn official(&self) -> Option<Official> { Some(("a2a.json", "SendMessageRequest", "/params")) }
    fn native(&self) -> Option<&'static [&'static str]> { Some(&["id", "thread", "parts"]) }
    fn encode(&self, m: &Message, b: &Blobs) -> Result<Vec<u8>> {
        let mut parts = vec![];
        for p in &m.parts {
            let mut o = match p {
                Part::Text { text } => json!({"text":text}),
                Part::Data { data, .. } => json!({"data":data}),
                Part::File { path: Some(p), .. } => return refuse("unsupported_part", format!("{p}: a local path means nothing to a remote agent; send the file")).map_err(Into::into),
                Part::File { blob, lines, .. } => {
                    let mut o = json!({"raw":b.b64(blob.as_ref().context("file")?)?});
                    if let Some(l) = lines { o["metadata"] = json!({EXT:{"lines":l}}); }
                    o
                }
                Part::Url { url, .. } => json!({"url":url}),
            };
            if let Part::Data { media_type, .. } | Part::File { media_type, .. } | Part::Url { media_type, .. } = p { opt(&mut o, "mediaType", media_type); }
            parts.push(o);
        }
        Ok(serde_json::to_vec(&json!({"jsonrpc":"2.0","id":m.id,"method":"SendMessage","params":{"message":{
            "messageId":m.id,"contextId":m.thread,"role":"ROLE_USER","parts":parts,"extensions":[EXT],
            "metadata":{EXT:rest(m, &["id","thread","parts"])}}}}))?)
    }
    fn decode(&self, w: &[u8], b: &mut Blobs, aware: bool) -> Result<Fields> {
        let v: Value = serde_json::from_slice(w)?;
        let m = &v["params"]["message"];
        let ext = if aware {
            let declared = m["extensions"]
                .as_array()
                .context("missing A2A extensions")?;
            let has = |key: &str| declared.iter().any(|v| v == key);
            let key = match (has(EXT), has(LEGACY_EXT)) {
                (true, false) => EXT,
                (false, true) => LEGACY_EXT,
                _ => bail!("missing or ambiguous em extension"),
            };
            let other = if key == EXT { LEGACY_EXT } else { EXT };
            if m["metadata"].get(other).is_some() || m["metadata"][key]["v"] != VERSION {
                bail!("inconsistent em extension or protocol version");
            }
            if m["parts"]
                .as_array()
                .context("parts")?
                .iter()
                .any(|p| p["metadata"].get(other).is_some())
            {
                bail!("mixed em extension versions");
            }
            key
        } else {
            EXT
        };
        let mut parts = vec![];
        for p in m["parts"].as_array().context("parts")? {
            let media_type = text_of(&p["mediaType"]);
            parts.push(if let Some(t) = p["text"].as_str() {
                Part::Text { text: t.into() }
            } else if let Some(d) = p.get("data") {
                Part::Data {
                    data: d.clone(),
                    media_type,
                }
            } else if let Some(r) = p["raw"].as_str() {
                Part::File {
                    path: None,
                    blob: Some(b.take_b64(r)?),
                    media_type,
                    lines: if aware {
                        text_of(&p["metadata"][ext]["lines"])
                    } else {
                        None
                    },
                }
            } else {
                Part::Url {
                    url: s(p, "url")?.into(),
                    media_type,
                }
            });
        }
        let mut f = Fields::from_iter([
            ("id".into(), m["messageId"].clone()),
            ("thread".into(), m["contextId"].clone()),
            ("parts".into(), serde_json::to_value(parts)?),
        ]);
        if aware {
            merge(&mut f, m["metadata"].get(ext))?;
        }
        Ok(f)
    }
}

// ---------------------------------------------------------------- AG-UI: one run per message, text streamed
pub struct AgUi;
impl Codec for AgUi {
    fn native(&self) -> Option<&'static [&'static str]> { Some(&["id", "thread", "parts"]) }
    fn encode(&self, m: &Message, _: &Blobs) -> Result<Vec<u8>> {
        let mut e = vec![json!({"type":"RUN_STARTED","threadId":m.thread,"runId":m.id}), json!({"type":"CUSTOM","name":"em.envelope","value":rest(m, &["id","thread","parts"])})];
        for (i, p) in m.parts.iter().enumerate() {
            let mid = format!("{}-{i}", m.id);
            if let Part::Text { text } = p {
                e.push(json!({"type":"TEXT_MESSAGE_START","messageId":mid,"role":"assistant"}));
                // Small chunks, so joined characters are split across events.
                for c in text.chars().collect::<Vec<_>>().chunks(if text.len() > 500 { 97 } else { 3 }) {
                    e.push(json!({"type":"TEXT_MESSAGE_CONTENT","messageId":mid,"delta":c.iter().collect::<String>()}));
                }
                e.push(json!({"type":"TEXT_MESSAGE_END","messageId":mid}));
            } else { e.push(json!({"type":"CUSTOM","name":"em.part","value":p})); }
        }
        e.push(json!({"type":"RUN_FINISHED","threadId":m.thread,"runId":m.id}));
        Ok(serde_json::to_vec(&e)?)
    }
    fn decode(&self, w: &[u8], _: &mut Blobs, aware: bool) -> Result<Fields> {
        let (mut f, mut parts, mut open, mut done) = (Fields::new(), vec![], None::<(String, String)>, false);
        let mut ext = None;
        for e in serde_json::from_slice::<Vec<Value>>(w)? {
            match s(&e, "type")? {
                "RUN_STARTED" => { f.insert("id".into(), e["runId"].clone()); f.insert("thread".into(), e["threadId"].clone()); }
                "CUSTOM" if !aware => {}
                "CUSTOM" if e["name"] == "em.envelope" => ext = Some(e["value"].clone()),
                "CUSTOM" => parts.push(e["value"].clone()),
                "TEXT_MESSAGE_START" => open = Some((s(&e, "messageId")?.into(), String::new())),
                "TEXT_MESSAGE_CONTENT" => { let o = open.as_mut().context("text outside a message")?; if o.0 != s(&e, "messageId")? { bail!("interleaved text"); } o.1 += s(&e, "delta")?; }
                "TEXT_MESSAGE_END" => parts.push(json!({"type":"text","text":open.take().context("end without start")?.1})),
                "RUN_FINISHED" => done = true,
                t => bail!("event {t}"),
            }
        }
        if !done || open.is_some() { bail!("run ended early"); }
        f.insert("parts".into(), json!(parts));
        if aware { merge(&mut f, ext.as_ref())?; }
        Ok(f)
    }
}

// ---------------------------------------------------------------- CloudEvents 1.0, structured JSON
pub struct CloudEvents;
impl Codec for CloudEvents {
    fn official(&self) -> Option<Official> { Some(("cloudevents.json", "", "")) }
    fn native(&self) -> Option<&'static [&'static str]> { Some(&["id", "from", "kind", "created_at", "parts"]) }
    fn encode(&self, m: &Message, _: &Blobs) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&json!({"specversion":"1.0","id":m.id,"source":format!("/em/agents/{}", m.from),"type":format!("em.message.{}", json!(m.kind).as_str().unwrap()),
            "time":m.created_at,"datacontenttype":"application/json","data":{"parts":m.parts,"em":rest(m, self.native().unwrap())}}))?)
    }
    fn decode(&self, w: &[u8], _: &mut Blobs, aware: bool) -> Result<Fields> {
        let v: Value = serde_json::from_slice(w)?;
        if v["specversion"] != "1.0" { bail!("specversion"); }
        let mut f = Fields::from_iter([
            ("id".into(), v["id"].clone()), ("from".into(), json!(s(&v, "source")?.strip_prefix("/em/agents/").context("source")?)),
            ("kind".into(), json!(s(&v, "type")?.strip_prefix("em.message.").context("type")?)), ("created_at".into(), v["time"].clone()), ("parts".into(), v["data"]["parts"].clone())]);
        if aware { merge(&mut f, v["data"].get("em"))?; }
        Ok(f)
    }
}

// ---------------------------------------------------------------- protobuf, for gRPC
fn to_pb(v: &Value) -> prost_types::Value {
    use prost_types::{ListValue, value::Kind as K};
    prost_types::Value { kind: Some(match v {
        Value::Null => K::NullValue(0), Value::Bool(b) => K::BoolValue(*b), Value::Number(n) => K::NumberValue(n.as_f64().unwrap()), Value::String(s) => K::StringValue(s.clone()),
        Value::Array(a) => K::ListValue(ListValue { values: a.iter().map(to_pb).collect() }), Value::Object(o) => K::StructValue(to_struct(o)),
    }) }
}
fn to_struct(o: &Map<String, Value>) -> prost_types::Struct { prost_types::Struct { fields: o.iter().map(|(k, v)| (k.clone(), to_pb(v))).collect() } }
fn from_pb(v: &prost_types::Value) -> Value {
    use prost_types::value::Kind as K;
    match &v.kind {
        None | Some(K::NullValue(_)) => Value::Null, Some(K::BoolValue(b)) => json!(b), Some(K::NumberValue(n)) => json!(n), Some(K::StringValue(s)) => json!(s),
        Some(K::ListValue(l)) => l.values.iter().map(from_pb).collect(), Some(K::StructValue(s)) => Value::Object(from_struct(s)),
    }
}
fn from_struct(s: &prost_types::Struct) -> Map<String, Value> { s.fields.iter().map(|(k, v)| (k.clone(), from_pb(v))).collect() }

pub struct Proto;
impl Codec for Proto {
    fn encode(&self, m: &Message, _: &Blobs) -> Result<Vec<u8>> {
        use pb::part::Content as C;
        let parts = m.parts.iter().map(|p| match p.clone() {
            Part::Text { text } => pb::Part { content: Some(C::Text(text)), ..Default::default() },
            Part::Data { data, media_type } => pb::Part { content: Some(C::Data(to_pb(&data))), media_type, lines: None },
            Part::File { path, blob, media_type, lines } => pb::Part { content: path.map(C::Path).or(blob.map(C::Blob)), media_type, lines },
            Part::Url { url, media_type } => pb::Part { content: Some(C::Url(url)), media_type, lines: None },
        }).collect();
        Ok(pb::Message { v: m.v.clone(), id: m.id.clone(), seq: m.seq, thread: m.thread.clone(), from: m.from.clone(), to: m.to.clone(),
            kind: Kind::ALL.iter().position(|k| *k == m.kind).unwrap() as i32 + 1, parts, reply_to: m.reply_to.clone(), timing: (m.timing == Timing::TurnEnd) as i32,
            expires_in_s: m.expires_in_s, hops: m.hops, origin: m.origin.clone().map(|o| pb::Origin { protocol: o.protocol, source: o.source, id: o.id }),
            meta: (!m.meta.is_empty()).then(|| to_struct(&m.meta)), created_at: m.created_at.clone() }.encode_to_vec())
    }
    fn decode(&self, w: &[u8], _: &mut Blobs, _: bool) -> Result<Fields> {
        use pb::part::Content as C;
        let p = pb::Message::decode(w)?;
        let parts = p.parts.into_iter().map(|x| { let (media_type, lines) = (x.media_type, x.lines); Ok(match x.content.context("empty part")? {
            C::Text(text) => Part::Text { text }, C::Data(d) => Part::Data { data: from_pb(&d), media_type }, C::Url(url) => Part::Url { url, media_type },
            C::Path(x) => Part::File { path: Some(x), blob: None, media_type, lines }, C::Blob(x) => Part::File { path: None, blob: Some(x), media_type, lines },
        }) }).collect::<Result<_>>()?;
        let m = Message { v: p.v, id: p.id, seq: p.seq, thread: p.thread, from: p.from, to: p.to, kind: *Kind::ALL.get((p.kind - 1) as usize).context("kind")?, parts, reply_to: p.reply_to,
            timing: if p.timing == 1 { Timing::TurnEnd } else { Timing::Soon }, expires_in_s: p.expires_in_s, deliver_within_s: None, start_within_s: None, attempt: None, hops: p.hops,
            origin: p.origin.map(|o| Origin { protocol: o.protocol, source: o.source, id: o.id }), meta: p.meta.map(|s| from_struct(&s)).unwrap_or_default(), created_at: p.created_at };
        let Value::Object(o) = m.value() else { unreachable!() };
        Ok(o)
    }
}
