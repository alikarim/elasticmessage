//! Explicit local pairing. The application never receives the operator's connection.
use em_client::Client;
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Write};
use std::path::Path;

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
            let path = Path::new(project);
            anyhow::ensure!(
                em_client::project_at(path)? == path,
                "use a canonical project directory"
            );
            // Discard input typed before the operator could inspect this request.
            if unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) } != 0 {
                return Err(io::Error::last_os_error().into());
            }
            eprintln!(
                "Request {request:?}\nApplication {:?} (PID {})\nEndpoint {:?} ({})\nProject {project:?}\nAllow this process to send questions and notices and cancel its own questions?\nCheck the request in the application. Type yes to allow.",
                em_broker::peer::program_label(v["program"].as_str().unwrap_or("unknown")),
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
            let path = Path::new(project);
            let project = match em_client::project_at(path) {
                Ok(root) => root,
                Err(e) if e.kind() == io::ErrorKind::NotFound && path.is_absolute() => {
                    path.to_owned()
                }
                Err(e) => return Err(e.into()),
            };
            let project = project
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("project must be UTF-8"))?;
            client.ensure()?;
            client.call("app.revoke", json!({"name":name,"project":project}))?;
            println!("Revoked.");
        }
        _ => anyhow::bail!("use em app allow REQUEST or em app revoke NAME PROJECT"),
    }
    Ok(())
}

pub(super) fn list(client: &Client) -> anyhow::Result<Vec<Value>> {
    let mut rows = Vec::new();
    let mut params = json!({});
    loop {
        let page = match client.call("app.list", params.clone()) {
            Ok(page) => page,
            // Agents still get their normal status. Pre-extension brokers
            // cannot report application grants.
            Err(e)
                if rows.is_empty()
                    && e.downcast_ref::<em_client::BrokerRefusal>()
                        .is_some_and(|r| r.is("unknown_method") || r.is("denied")) =>
            {
                return Ok(rows);
            }
            Err(e) => return Err(e),
        };
        let items = page["applications"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("invalid application list"))?;
        rows.extend_from_slice(items);
        if page["next"].is_null() {
            return Ok(rows);
        }
        let key = |p: &Value| {
            (
                p["name"].as_str().unwrap_or_default().to_owned(),
                p["project"].as_str().unwrap_or_default().to_owned(),
            )
        };
        anyhow::ensure!(
            !items.is_empty() && key(&page["next"]) > key(&params["after"]),
            "application cursor did not advance"
        );
        params = json!({"after":page["next"]});
    }
}

pub(super) fn print_status(rows: &[Value]) {
    if rows.is_empty() {
        return;
    }
    println!("\nApplications");
    for row in rows {
        let state = row["pid"]
            .as_i64()
            .map_or_else(|| "offline".to_owned(), |pid| format!("PID {pid}"));
        println!(
            "  {:<16} {:<12} {:?}",
            row["name"].as_str().unwrap_or_default(),
            state,
            row["project"].as_str().unwrap_or_default()
        );
    }
}
