//! Explicit local pairing. The client never receives the operator's connection.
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
            let v = client.call("client.inspect", key.clone())?;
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
                "Request {request:?}\nClient {:?} (PID {})\nParticipant {:?} ({})\nProject {project:?}\nAllow this process to send questions and notices and cancel its own questions?\nCheck the request in the client. Type yes to allow.",
                em_peer::program_label(v["program"].as_str().unwrap_or("unknown")),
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
            anyhow::ensure!(answer.trim() == "yes", "client not approved");
            client.call("client.allow", key)?;
            println!("Client approved for this broker lifetime.");
        }
        [op, name, project] if op == "revoke" => {
            client.ensure()?;
            let routes = routes(client)?;
            let path = revoke_target(name, project, &routes)?;
            revoke(client, name, &path)?;
        }
        [op, flag, name, project] if op == "revoke" && flag == "--exact" => {
            client.ensure()?;
            revoke(client, name, Path::new(project))?;
        }
        _ => {
            anyhow::bail!("use em client allow REQUEST or em client revoke [--exact] NAME PROJECT")
        }
    }
    Ok(())
}

fn revoke(client: &Client, name: &str, path: &Path) -> anyhow::Result<()> {
    let project = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("project must be UTF-8"))?;
    client.call("client.revoke", json!({"name":name,"project":project}))?;
    println!("Revoked {name:?} for {project:?}.");
    Ok(())
}

// An explicit path never selects an ancestor. Repeating a revoke after the
// route disappeared must not withdraw a second grant.
fn revoke_target(name: &str, project: &str, rows: &[Value]) -> anyhow::Result<std::path::PathBuf> {
    let paths = || {
        rows.iter()
            .filter(|r| r["name"] == name)
            .filter_map(|r| r["project"].as_str())
            .map(Path::new)
    };
    if project == "." {
        let cwd = std::env::current_dir()?.canonicalize()?;
        let root = em_client::project_at(&cwd)?;
        anyhow::ensure!(
            !paths().any(|p| p == cwd) && paths().filter(|p| p.starts_with(&root)).count() <= 1,
            "use the exact project path from em status instead of ."
        );
        return Ok(root);
    }
    let path = std::path::absolute(project)?;
    anyhow::ensure!(!project.is_empty(), "give the project path from em status");
    let registered = paths().any(|p| p == path);
    if let Ok(real) = path.canonicalize() {
        // A former project can now be a symlink to a second registration.
        // Require an unchanging spelling so a repeated command is safe too.
        if registered {
            anyhow::ensure!(
                real == path || !paths().any(|p| p == real),
                "two routes match this link. Use em client revoke --exact NAME PROJECT with the absolute path from em status"
            );
        } else {
            return Ok(real);
        }
    }
    Ok(path)
}

pub(super) fn list(client: &Client) -> anyhow::Result<Vec<Value>> {
    match routes(client) {
        // Agent status and older brokers have no client list.
        Err(e)
            if e.downcast_ref::<em_client::BrokerRefusal>()
                .is_some_and(|r| r.is("unknown_method") || r.is("denied")) =>
        {
            Ok(vec![])
        }
        result => result,
    }
}

fn routes(client: &Client) -> anyhow::Result<Vec<Value>> {
    let mut rows = Vec::new();
    let mut params = json!({});
    loop {
        let page = client.call("client.list", params.clone())?;
        let items = page["clients"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("invalid client list"))?;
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
            "client cursor did not advance"
        );
        params = json!({"after":page["next"]});
    }
}

pub(super) fn print_status(rows: &[Value]) {
    if rows.is_empty() {
        return;
    }
    println!("\nClients");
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
