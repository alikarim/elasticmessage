//! Optional operator metadata. Values never select code, programs or sockets.
use em_protocol::{Refusal, refuse};
use serde_json::Value;

// An older v3 broker can also start a session. Its insert must revoke stale
// routing information even though it doesn't know the extension.
pub(crate) const SCHEMA:&str="CREATE TABLE IF NOT EXISTS participant_reach(
 agent TEXT PRIMARY KEY REFERENCES agents(name), descriptor TEXT NOT NULL CHECK(json_valid(descriptor)));
 CREATE TRIGGER IF NOT EXISTS clear_reach AFTER INSERT ON sessions
 BEGIN DELETE FROM participant_reach WHERE agent=NEW.agent; END;";

pub(crate) fn descriptor(value: Option<&Value>) -> Result<Option<String>, Refusal> {
    let Some(v) = value else { return Ok(None) };
    let body = v.to_string();
    let via = v["via"].as_str().unwrap_or_default();
    let target = v["target"].as_str().unwrap_or_default();
    if body.len()>512 || !v.as_object().is_some_and(|o|o.keys().all(|k|matches!(k.as_str(),"via"|"target"|"resume")))
 || via.len()>32 || !via.starts_with(|c:char|c.is_ascii_lowercase()) || !via.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||b"._-".contains(&b))
 || target.trim().is_empty() || target.len()>256 || target.chars().any(|c|c.is_control() || matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
 || v.get("resume").is_some_and(|r|!r.is_boolean()){
 return refuse("invalid","reach requires a short lowercase via, a printable target and optional boolean resume");
 }
    Ok(Some(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn bounded_data_only() {
        for v in [
            json!(null),
            json!({"via":"A","target":"x"}),
            json!({"via":"a","target":"x","run":"x"}),
            json!({"via":"a","target":"a\n"}),
            json!({"via":"a","target":"é".repeat(129)}),
            json!({"via":"a","target":"x","resume":2}),
            json!({"via":"a","target":"\\".repeat(256)}),
        ] {
            assert!(descriptor(Some(&v)).is_err());
        }
    }
}
