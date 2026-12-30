//! Explicit local pairing. The application never receives the operator's connection.
use em_client::Client;
use serde_json::json;
use std::io::{self, IsTerminal, Write};

pub(super) fn command(client: &Client, args: &[String]) -> anyhow::Result<()> {
    match args {
        [op, request] if op == "allow" => {
            anyhow::ensure!(
                io::stdin().is_terminal() && io::stderr().is_terminal(),
                "confirm in your own terminal"
            );
            let key = json!({"request":request});
            let v = client.call("app.inspect", key.clone())?;
            let project = v["project"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("missing project"))?;
            let path = std::path::Path::new(project);
            let real = path.canonicalize()?;
            anyhow::ensure!(
                real.is_dir()
                    && real == path
                    && real
                        .ancestors()
                        .find(|p| p.join(".git").exists())
                        .unwrap_or(&real)
                        == path,
                "use a canonical project directory"
            );
            eprintln!(
                "Request {request:?}\nApplication {:?} (PID {})\nEndpoint {:?} ({})\nProject {project:?}\nAllow this process to send questions and notices and cancel its own questions?\nCheck the request in the application. Type yes to allow.",
                v["program"].as_str().unwrap_or("unknown"),
                v["pid"],
                v["name"].as_str().unwrap_or("unknown"),
                if v["existing"] == true {
                    "existing name"
                } else {
                    "new name"
                }
            );
            io::stderr().flush()?;
            let mut answer = String::new();
            io::stdin().read_line(&mut answer)?;
            anyhow::ensure!(answer.trim() == "yes", "application not approved");
            client.call("app.allow", key)?;
            println!("Application approved for this broker lifetime.");
        }
        [op, name, project] if op == "revoke" => {
            client.call("app.revoke", json!({"name":name,"project":project}))?;
            println!("Revoked.");
        }
        _ => anyhow::bail!("use em app allow REQUEST or em app revoke NAME PROJECT"),
    }
    Ok(())
}
