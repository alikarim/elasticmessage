//! Optional, single-launch link to the desktop composer. Only the launcher can
//! submit the draft. The broker gets an ordinary agent call, with no "from" override.
use em_client::Client;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

pub fn start(c: &Client, name: &str, link: Option<String>) {
    let Some(link) = link else { return };
    let c = c.clone();
    let name = name.to_owned();
    std::thread::spawn(move || {
        if let Err(e) = serve(&c, &name, &link) {
            eprintln!("em: desktop composer disconnected: {e}");
        }
    });
}

fn serve(c: &Client, name: &str, link: &str) -> anyhow::Result<()> {
    let fields: Vec<_> = link.split(':').collect();
    anyhow::ensure!(
        fields.len() == 3
            && fields[1..]
                .iter()
                .all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())),
        "invalid composer link"
    );
    let timeout = Duration::from_secs(5);
    let mut socket = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, fields[0].parse::<u16>()?).into(),
        timeout,
    )?;
    socket.set_write_timeout(Some(timeout))?;
    socket.set_read_timeout(Some(timeout))?;
    writeln!(
        socket,
        "{}",
        json!({"name":name,"key":fields[1],"pid":std::process::id()})
    )?;
    let mut reader = BufReader::new(socket.try_clone()?);
    let mut proof = String::new();
    reader.by_ref().take(66).read_line(&mut proof)?;
    anyhow::ensure!(
        proof == format!("{}\n", fields[2]),
        "unexpected desktop peer"
    );
    socket.set_read_timeout(None)?;
    loop {
        let mut line = String::new();
        if reader.by_ref().take(65536).read_line(&mut line)? == 0 {
            return Ok(());
        }
        anyhow::ensure!(line.ends_with('\n'), "composer frame too long");
        let draft: Value = serde_json::from_str(&line)?;
        let answer = match send(c, name, &draft) {
            Ok(value) => json!({"id":value["id"],"note":value["note"]}),
            Err(e) => json!({"error":e.to_string()}),
        };
        writeln!(socket, "{answer}")?;
    }
}

fn send(c: &Client, name: &str, d: &Value) -> anyhow::Result<Value> {
    let kind = d["kind"].as_str().unwrap_or_default();
    let to = d["to"].as_str().unwrap_or_default();
    let text = d["text"].as_str().unwrap_or_default();
    anyhow::ensure!(
        matches!(kind, "ask" | "tell" | "task")
            && to != name
            && to.len() <= 32
            && to.starts_with(|x: char| x.is_ascii_lowercase())
            && to
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !text.trim().is_empty()
            && text.len() <= 16384,
        "invalid desktop message"
    );
    let kind = if kind == "tell" { "inform" } else { kind };
    c.call(
        "message.send",
        json!({"kind":kind,"to":[to],"parts":[{"type":"text","text":text}]}),
    )
}
