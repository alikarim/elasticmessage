//! Local inference and configured chat endpoints. The application supplies the
//! model host next to em. The broker owns sessions and delivery as usual.
use em_client::{
    Client,
    adapter::{Adapter, Launch, Start},
};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub enum Model {
    Local,
    Server,
}
fn program() -> anyhow::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("model-agent.mjs"))
}
impl Adapter for Model {
    fn name(&self) -> &'static str {
        match self {
            Self::Local => "model",
            Self::Server => "server",
        }
    }
    fn title(&self) -> &'static str {
        match self {
            Self::Local => "Local Model",
            Self::Server => "OpenAI-Compatible Server",
        }
    }
    fn executable(&self) -> &'static str {
        "node"
    }
    fn accepts(&self, args: &[String]) -> anyhow::Result<()> {
        anyhow::ensure!(
            args.len() == 2
                && args[0] == "--config"
                && Path::new(&args[1]).is_absolute()
                && Path::new(&args[1]).is_file(),
            "Choose a model in the IDE or pass --config with an absolute model configuration path"
        );
        anyhow::ensure!(program()?.is_file(), "Install model-agent.mjs beside em");
        Ok(())
    }
    fn new_reference(&self) -> Option<String> {
        let mut bytes = [0u8; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .ok()?;
        Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }
    fn start(&self, c: &Client, l: &Launch) -> anyhow::Result<Start> {
        let reference = l
            .reference
            .ok_or_else(|| anyhow::anyhow!("No model conversation"))?;
        anyhow::ensure!(
            reference.len() == 32 && reference.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid conversation"
        );
        let mut command = Command::new(self.executable());
        command.arg(program()?).args(l.args).env(
            "EM_MODEL_LAUNCH",
            serde_json::to_string(&json!({
                "tools":l.back.tools, "hook":l.back.hook, "notice":l.notice,
                "history":c.home.join("run").join(format!("{reference}.json"))
            }))?,
        );
        Ok(Start {
            command,
            beside: None,
        })
    }
    fn hook(&self, c: &Client, event: &str) -> i32 {
        match hook(c, event) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        }
    }
}
fn hook(c: &Client, event: &str) -> anyhow::Result<()> {
    let limit = Duration::from_secs(2);
    match event {
        "working" | "idle" | "blocked" => {
            c.call_in("session.state", json!({"state":event}), limit)?;
        }
        "context" => {
            let input: Value = serde_json::from_reader(std::io::stdin())?;
            let mut context = json!({"brief": c.current_brief()});
            if input["restore"] == true {
                // Only metadata about already visible work. Do not promote peer text.
                let requests = c.call_in("requests.list", json!({}), limit)?;
                context["pending"] = Value::Array(requests.as_array().into_iter().flatten().rev()
                    .filter(|r| r["shown"] == true && matches!(r["state"].as_str(), Some("open" | "accepted")))
                    .take(8).map(|r| json!({"id": r["id"], "from": r["from"], "to": r["to"], "kind": r["kind"], "state": r["state"], "attempt": r["attempt"]})).collect());
            }
            println!("{context}");
        }
        "wait" => {
            let point = c.wait(true).ok_or_else(|| anyhow::anyhow!("Wait ended"))?;
            println!("{}", if point == "brief" { "idle" } else { &point });
        }
        "take" => {
            let input: Value = serde_json::from_reader(std::io::stdin())?;
            if let Some(item) = c.take(input["point"].as_str().unwrap_or("idle"), limit)? {
                println!("{}", json!({"text":item.text(),"receipt":item.receipt()}));
            }
        }
        "confirm" => {
            let receipt: Value = serde_json::from_reader(std::io::stdin())?;
            c.given(&receipt, limit);
            c.confirm(&receipt, limit)?;
        }
        _ => anyhow::bail!("Unknown model event"),
    }
    Ok(())
}
