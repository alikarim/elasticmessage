//! The driver of tests/messages for this implementation: one message per line in, its hash or a refusal per line out.
use em_protocol::*;
use std::io::{BufRead, Write};
fn main() -> std::io::Result<()> {
    for line in std::io::stdin().lock().lines() {
        let r = read(&line?).and_then(|v| serde_json::from_value::<Message>(v).map_err(|e| Refusal { code: "invalid", why: e.to_string() })).and_then(|m| m.validate().map(|_| m.hash()));
        println!("{}", match r { Ok(h) => serde_json::json!({"hash": h}), Err(_) => serde_json::json!({"refused": true}) }); std::io::stdout().flush()?;
    }
    Ok(())
}
