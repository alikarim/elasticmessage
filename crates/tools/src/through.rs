//! For an application that starts its MCP servers itself, outside any terminal. The broker would take such a server for
//! nobody. So this one only passes calls on to a program that the person has started in a terminal, and that asks them.
use crate::{lines, result, simple, told};
use em_client::Client;
use serde_json::{Value, json};
use std::{
    io::{BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// Where the program in the terminal listens.
pub fn socket(c: &Client, name: &str) -> PathBuf {
    c.home.join("run").join(format!("mcp-{name}.sock"))
}
/// The line to this program, and the calls that wait for an answer.
#[derive(Default)]
struct Line {
    to: Option<UnixStream>,
    open: Vec<Value>,
}
fn say(v: &Value) -> std::io::Result<()> {
    let mut o = std::io::stdout().lock();
    writeln!(o, "{v}")?;
    o.flush()
}

fn forward(s: &mut UnixStream, value: &Value) {
    if writeln!(s, "{value}").is_err() {
        eprintln!("em: lost connection while forwarding MCP traffic");
        // Wake the reader to resolve pending calls as uncertain.
        let _ = s.shutdown(std::net::Shutdown::Both);
    }
}
/// Whether the call was carried out, nobody knows here. That must not become a failure.
const LOST: &str = "The connection to Elastic Message ended before there was an answer, so nobody knows whether this was carried out. Do not simply repeat it: something may have been sent. Tell the person.";

pub fn serve(c: &Client, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        em_protocol::name_ok(name) && !matches!(name, "broker" | "user"),
        "invalid participant name"
    );
    let line: Arc<Mutex<Line>> = Default::default();
    for q in lines(BufReader::new(std::io::stdin())) {
        if let Some(a) = simple(&q, true, || told(c, name)) {
            say(&a)?;
            continue;
        }
        if q["method"] == "notifications/cancelled" {
            let mut l = line.lock().unwrap_or_else(|e| e.into_inner());
            l.open.retain(|i| *i != q["params"]["requestId"]);
            if let Some(s) = &mut l.to {
                forward(s, &q);
            }
            continue;
        }
        if q["id"].is_null() {
            continue;
        }
        let mut l = line.lock().unwrap_or_else(|e| e.into_inner());
        if l.to.is_none() {
            let Ok(s) = UnixStream::connect(socket(c, name)) else {
                say(&result(
                    &q["id"],
                    Err(format!(
                        "Not connected to Elastic Message; nothing was done. The person has to run this in a terminal, in the folder of the project, and leave it open: em run mcp --name {name}"
                    )),
                ))?;
                continue;
            };
            let from = s.try_clone()?;
            l.to = Some(s);
            let line = line.clone();
            std::thread::spawn(move || {
                for a in em_client::frames(BufReader::new(from), 4 * 1024 * 1024) {
                    let Ok(Ok(a)) = a.map(|a| serde_json::from_str::<Value>(&a)) else {
                        break;
                    };
                    let mut l = line.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(n) = l.open.iter().position(|i| *i == a["id"]) else {
                        continue;
                    };
                    l.open.remove(n);
                    if say(&a).is_err() {
                        eprintln!("em: MCP output closed before delivery");
                        break;
                    }
                    if let Some(s) = &mut l.to {
                        forward(s, &json!({"shown": a["id"]}));
                    }
                }
                let mut l = line.lock().unwrap_or_else(|e| e.into_inner());
                l.to = None;
                for id in std::mem::take(&mut l.open) {
                    if say(&result(&id, Err(LOST.into()))).is_err() {
                        break;
                    }
                }
            });
        }
        if l.open.len() >= 32 {
            say(&result(&q["id"], Err("Too many pending requests".into())))?;
            continue;
        }
        l.open.push(q["id"].clone());
        if let Some(s) = &mut l.to {
            forward(s, &q);
        } // if it is closed, the thread above answers
    }
    Ok(())
}

#[test]
fn failed_forward_wakes_the_reader() {
    use std::io::Read;
    use std::net::Shutdown;
    let (mut writer, _peer) = UnixStream::pair().unwrap();
    let mut reader = writer.try_clone().unwrap();
    reader
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .unwrap();
    writer.shutdown(Shutdown::Write).unwrap();
    forward(&mut writer, &json!({"id": 1}));
    assert_eq!(reader.read(&mut [0; 1]).unwrap(), 0);
}
