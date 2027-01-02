//! The `em` command. For the person: run, status, retry, close. The rest is started by hosts.
mod client;
mod composer;
#[cfg(feature = "remote-client")]
mod remote;
mod worktree;
use em_adapter_agy::Agy;
use em_adapter_claude::Claude;
use em_adapter_codex::{Codex, guard};
use em_adapter_mcp::Mcp;
use em_adapter_pi::Pi;
use em_adapter_model::Model;
use em_client::{Client, taken::May, adapter::{Adapter, Back, Launch}, private_dir, private_file, project};
use serde_json::{Value, json};
use std::{path::{Path, PathBuf}, sync::atomic::{AtomicBool, AtomicI32, Ordering}};

const HELP: &str = "em run claude|codex|agy|pi --name NAME [--tasks-from A,B] [--brief FILE] [--reach JSON] [--worktree DIR] [--resume|--resume-or-new] [-- HOST ARGUMENTS]
em run model|server --name NAME [--tasks-from A,B] [--brief FILE] [--reach JSON] [--resume|--resume-or-new] -- --config FILE
    Start an agent that can exchange messages. No settings are changed; em writes to EM_HOME (~/.em).
    em run mcp --name NAME [-- PROGRAM ARGUMENTS] is for any other program that can use MCP servers. With PROGRAM it runs here,
    and its settings name the server `em mcp`. Without, an application connects, and you are asked. It takes no tasks.
    --tasks-from  agents that may give this one work; without it they may only ask and tell
    --reach JSON  optional operator routing metadata (via, target, optional resume), not a command
    --worktree DIR  start claude, codex, agy or pi in a linked Git checkout of this project
    --brief FILE  read at launch and on change. FILE.now wakes an idle agent once. Keep both out of agent-writable folders.
                  Each uses up to 3,000 characters by default. Set EM_EXTENDED_BRIEF=1 at launch for 12,000.
    --resume      continue this agent's last conversation
    --resume-or-new  the same, or a new one if there is none; for programs that start an agent again with the same command
em client allow REQUEST      approve one local client process in your terminal
em client revoke NAME PROJECT withdraw sending and new notes for that project
em client revoke --exact NAME PROJECT use the absolute path from status verbatim
em status [--all] [--json]   agents, clients and open requests
em retry ID [ATTEMPT [SEEN]] hand an escalated or interrupted request back to the agent
em close ID [ATTEMPT [SEEN]] close a request; nothing more is owed. Copy the numbers after the id in `em status`, if there are any:
                             the attempt, and how many findings there were";

/// The agents that this app can start.
const ADAPTERS: [&dyn Adapter; 7] = [
    &Claude,
    &Codex,
    &Agy,
    &Pi,
    &Model::Local,
    &Model::Server,
    &Mcp,
];
fn adapter(name: &str) -> Option<&'static dyn Adapter> {
    ADAPTERS.into_iter().find(|a| a.name() == name)
}
/// This one executable is also the broker, the hooks, the tools and the guard.
fn back(home: &Path, host: &str) -> anyhow::Result<Back> {
    let e = std::env::current_exe()?;
    let (e, h) = match (e.to_str(), home.to_str()) { (Some(e), Some(h)) if !e.contains('\'') && !h.contains('\'') => (e, h), _ => anyhow::bail!("paths with quotes are not supported") };
    let to = |l: &[&str]| l.iter().map(|x| x.to_string()).collect();
    Ok(Back { tools: to(&[e, "--home", h, "mcp"]), hook: to(&[e, "--home", h, "hook", host]), guard: to(&[e, "guard"]) })
}
fn main() {
    // SAFETY: startup is single threaded. Keep the one-use link out of the broker, hosts and hooks.
    let composer = std::env::var("EM_COMPOSER").ok();
    unsafe { std::env::remove_var("EM_COMPOSER") };
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(feature = "remote-client")]
    if matches!(a.first().map(String::as_str), Some("connect" | "--server")) {
        if let Err(e) = remote::command(&a) {
            eprintln!("em remote: {e}");
            std::process::exit(2);
        }
        return;
    }
    let home = if a.first().is_some_and(|x| x == "--home") && a.len() > 1 {
        a.remove(0);
        PathBuf::from(a.remove(0))
    } else {
        std::env::var_os("EM_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".em"))
    };
    let broker = std::env::current_exe()
        .map(|e| {
            vec![
                e.into(),
                "--home".into(),
                home.clone().into(),
                "broker".into(),
            ]
        })
        .unwrap_or_default();
    let c = Client { home, broker };
    if matches!(a.first().map(String::as_str), Some("retry" | "close"))
        && a.get(1).is_some_and(|arg| arg == "--")
    {
        a.remove(1);
    }
    let r = match a.first().map(String::as_str) {
        Some("client") => client::command(&c, &a[1..]),
        Some("broker") => em_server::serve(&c.home),
        Some("guard") if a.len() > 1 => std::process::exit(guard(&a[1..])),
        Some(em_client::taken::IN_TIME) => std::process::exit(match em_client::taken::begin(&a[1..], &em_client::taken::records()) { May::Begin => 0, May::Begun => { eprintln!("Not run again: the work of this attempt was begun before, with this same check. If that was you, look at what it has done; then go on, or repeat what failed, without the check. If you do not know of it, do nothing."); 1 } May::TooLate => { eprintln!("Too late: the time in which you may begin is over, and the command after this check was not run. Do not begin. Use the em tool `answer` with outcome `failed`, and say that you did not begin."); 1 } }),
        Some("mcp") => match (a.get(1).map(String::as_str), a.get(2)) { (Some("--as"), Some(n)) => em_tools::through::serve(&c, n), (Some("--page"), Some(n)) => em_tools::serve(&c, n.parse().ok()), _ => em_tools::serve(&c, None) },
        Some("hook") => std::process::exit(match (a.get(1).and_then(|n| adapter(n)), a.get(2)) { (Some(x), Some(e)) => x.hook(&c, e), _ => 0 }),
        Some("run") => run(&c, &a[1..], composer),
        Some("status") if a[1..].iter().all(|x| matches!(x.as_str(), "--all" | "--json")) => status(&c, &a),
        Some(k @ ("retry" | "close")) if (2..=4).contains(&a.len()) && em_client::decision_id(&a[1]) && a[2..].iter().all(|n| n.parse::<u64>().is_ok()) => c.call(&format!("request.{k}"), json!({"id": a[1], "attempt": a.get(2).and_then(|n| n.parse::<u64>().ok()), "findings": a.get(3).and_then(|n| n.parse::<u64>().ok())})).map(|_| println!("Done.")),
        None | Some("--help" | "-h" | "help") => { println!("{HELP}"); Ok(()) }
        Some("--version" | "-V") if a.len() == 1 => {
            println!("em {} (em/0.3)", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!("Invalid command or arguments. See em --help.");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        eprintln!("em: {e}");
        std::process::exit(1);
    }
}
fn run(c: &Client, a: &[String], composer: Option<String>) -> anyhow::Result<()> {
    let (mine, theirs) = match a.iter().position(|x| x == "--") { Some(i) => (&a[..i], &a[i + 1..]), None => (a, &a[a.len()..]) };
    let host = mine.first().map(String::as_str).unwrap_or(""); let (mut name, mut tasks, mut brief, mut resume, mut or_new) = (None, vec![], None, false, false);
    let Some(adapter) = adapter(host) else {
        let choices = ADAPTERS.map(|a| format!("em run {}", a.name()));
        anyhow::bail!("which agent? {}, or {}", choices[..choices.len() - 1].join(", "), choices[choices.len() - 1]);
    };
    let mut reach = None;
    let mut checkout = None;
    let mut i = 1;
    while i < mine.len() {
        match (mine[i].as_str(), mine.get(i + 1)) {
            ("--worktree", Some(dir)) if checkout.is_none() => {
                checkout = Some(Path::new(dir));
                i += 1;
            }
            ("--reach", Some(r)) if reach.is_none() => {
                reach = Some(serde_json::from_str::<Value>(r)?);
                i += 1;
            }
            ("--name", Some(n)) => {
                name = Some(n.clone());
                i += 1;
            }
            ("--tasks-from", Some(t)) => {
                tasks = t.split(',').map(Into::into).collect();
                i += 1;
            }
            ("--brief", Some(f)) => {
                brief = Some(f.clone());
                i += 1;
            }
            ("--resume", _) => resume = true,
            ("--resume-or-new", _) => {
                resume = true;
                or_new = true;
            }
            (x, _) => anyhow::bail!("unknown option {x}; put the agent's own options after --"),
        }
        i += 1;
    }
    let name: String = name.ok_or_else(|| anyhow::anyhow!("give it a name: --name {host}-1"))?;
    if !tasks.is_empty() && !adapter.takes_tasks() { anyhow::bail!("an {} takes no tasks: em cannot see when its conversation changes, so interrupted work could be done twice", adapter.title()); }
    if resume && !adapter.takes_tasks() { anyhow::bail!("em does not know the conversations of an {}; start it without --resume", adapter.title()); }
    if brief.is_some() && !adapter.takes_tasks() { anyhow::bail!("an {} cannot be given a brief: em does not start its conversation", adapter.title()); }
    let brief = brief.map(|f| em_client::brief::check(&f)).transpose()?;
    // What can be known beforehand is, so that a start that must fail leaves no trace. Without a terminal the broker says why not.
    adapter.accepts(theirs)?;
    let checkout = if let Some(dir) = checkout {
        use anyhow::Context;
        anyhow::ensure!(
            matches!(host, "claude" | "codex" | "agy" | "pi"),
            "--worktree supports claude, codex, agy and pi"
        );
        anyhow::ensure!(
            !theirs.iter().any(|a| {
                matches!(a.split('=').next(), Some("--cd" | "--cwd" | "--worktree"))
                    || a.starts_with("-C")
                    || (host == "claude" && a.starts_with("-w"))
            }),
            "choose the host directory only once with --worktree"
        );
        Some(worktree::resolve(dir).context("expected a linked Git worktree of this project")?)
    } else {
        None
    };
    if adapter.takes_tasks() && std::fs::File::open("/dev/tty").is_ok() && !std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join(adapter.executable()).is_file()) { anyhow::bail!("{} was not found: no program `{}` in PATH", adapter.title(), adapter.executable()); }
    // Relative store paths in hooks and tools must still name the original store.
    let mut absolute;
    let c = if checkout.is_some() && c.home.is_relative() {
        anyhow::ensure!(!c.home.as_os_str().is_empty(), "empty home directory");
        absolute = c.clone();
        absolute.home = std::env::current_dir()?.join(&c.home);
        &absolute
    } else {
        c
    };
    c.ensure()?;
    let last = if resume { let l = c.last(&name, host)?; if l.is_none() && !or_new { anyhow::bail!("{name} has no earlier {host} conversation"); } l } else { None };
    let reference = last.clone().or_else(|| adapter.new_reference());
    let o = c.open_with_reach(&name, host, reference.as_deref(), &tasks, reach)?;
    // Not before: a start that is refused changes nothing.
    let kept = brief
        .as_ref()
        .map(|_| c.home.join("run").join(format!("{name}.brief")));
    let brief = match brief {
        Some(f) => {
            // Also a link to it, or from it: who can replace the link can change what it says.
            let inside = |x: &std::path::Path| {
                project().is_ok_and(|p| leads_through(x, std::path::Path::new(&p)))
                    || checkout.as_ref().is_some_and(|p| leads_through(x, p))
            };
            let mut now = f.clone().into_os_string();
            now.push(".now");
            if inside(&f) || inside(now.as_ref()) {
                println!(
                    "Note: the brief is inside the project. An agent that may change files there can change what it says for you.\n"
                );
            }
            em_client::brief::begin(f, c.home.join("run").join(format!("{name}.brief")))?
        }
        None => String::new(),
    };
    em_client::brief::configure(kept)?;
    if adapter.takes_tasks() {
        composer::start(c, &name, composer);
    }
    // While an agent runs, so does the broker.
    let k = c.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let _ = k.ensure();
    });
    // Model hosts read the current text at inference time. Keep only the instructions.
    let initial = if matches!(host, "model" | "server") {
        brief.split_once("\n\n<brief>\n").map_or(brief.as_str(), |(instructions, _)| instructions)
    } else {
        &brief
    };
    let n = adapter.notice(&name, &tasks) + initial;
    connected(c, &name, adapter.title(), &tasks, &n); let back = back(&c.home, host)?;
    // What waits for the person is not the agent's to answer.
    let undecided = o["undecided"].as_u64().unwrap_or(0); let owed = o["owed"].as_u64().unwrap_or(0).saturating_sub(undecided);
    if owed > 0 { println!("{name} still owes {owed} answer(s) and will be reminded of them.\n"); }
    if undecided > 0 { println!("{undecided} request(s) to {name} wait for your decision: em status\n"); }
    // Ctrl-C belongs to the agent's own interface.
    unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN); }
    let t = std::time::Instant::now();
    let launch = |reference: Option<&str>, resume| {
        let settings = Launch {
            reference,
            resume,
            notice: &n,
            args: theirs,
            back: &back,
            worktree: checkout.as_deref(),
        };
        host_process(c, adapter, &settings)
    };
    let mut r = launch(reference.as_deref(), last.is_some());
    // Hosts keep a conversation only once somebody has spoken in it, and refuse to continue one that they did not keep.
    if or_new && last.is_some() && !ASKED.load(Ordering::SeqCst) && t.elapsed().as_secs() < 10 && !matches!(r, Ok(0)) {
        println!("\n{name}'s last conversation cannot be continued. It begins a new one.\n");
        let new = adapter.new_reference(); if let Some(x) = &new { c.call("session.ref", json!({"ref": x}))?; }
        r = launch(new.as_deref(), false);
    }
    let _ = c.call("session.end", json!({}));
    std::process::exit(r?);
}
/// Does the way to `x` lead through the folder, at any step and through any link? Who can write there can lead it elsewhere, also
/// if nothing is at its end yet. With more links than any system follows the answer is yes.
fn leads_through(x: &std::path::Path, folder: &std::path::Path) -> bool {
    use std::path::{Component, PathBuf}; let parts = |x: &std::path::Path| x.components().rev().map(|c| c.as_os_str().to_owned()).collect::<Vec<_>>();
    let (mut to_go, mut at, mut links) = (parts(x), PathBuf::from("/"), 0);
    while let Some(c) = to_go.pop() {
        match std::path::Path::new(&c).components().next() {
            Some(Component::RootDir) => at = "/".into(), Some(Component::ParentDir) => { at.pop(); }
            Some(Component::Normal(n)) => { let next = at.join(n); if let Ok(to) = std::fs::read_link(&next) { links += 1; if links > 64 { return true; } to_go.extend(parts(&to)); } else { at = std::fs::canonicalize(&next).unwrap_or(next); } }
            _ => {}
        }
        if at.starts_with(folder) { return true; }
    }
    false
}
/// What the person sees first: who may do what, and where to read all that the agent is told.
fn connected(c: &Client, name: &str, title: &str, tasks: &[String], notice: &str) {
    use std::io::IsTerminal;
    let project = project().unwrap_or_default(); let project = project.rsplit('/').next().unwrap_or("");
    println!("✓ Connected to Elastic Message\n  {name} · {title} · {project}");
    println!("  {}", if tasks.is_empty() { "Other agents may ask and tell, not give tasks.".into() } else { format!("{} may give tasks; others may only ask and tell.", tasks.join(" and ")) });
    let file = c.home.join("run").join(format!("{name}.txt"));
    // Without the file the text itself is shown: the person can always see what the agent is told.
    if private_dir(&c.home.join("run")).and_then(|_| private_file(&file, false)).and_then(|mut f| std::io::Write::write_all(&mut f, format!("{notice}\n").as_bytes())).is_err() { println!("  {name} is told: {notice}\n"); return; }
    let path = file.display().to_string();
    let link: String = path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    if std::io::stdout().is_terminal() { println!("  Instructions: \x1b]8;;file://{link}\x1b\\{path}\x1b]8;;\x1b\\\n"); } else { println!("  Instructions: {path}\n"); }
}
fn host_process(c: &Client, adapter: &dyn Adapter, l: &Launch) -> anyhow::Result<i32> {
    use std::os::unix::process::CommandExt;
    let s = adapter.start(c, l)?; let (_beside, mut k) = (s.beside, s.command);
    l.prepare_host(&mut k);
    em_client::brief::for_host(&mut k);
    unsafe { k.pre_exec(|| { libc::signal(libc::SIGINT, libc::SIG_DFL); Ok(()) }); }
    let mut child = k.spawn().map_err(|e| anyhow::anyhow!("could not start {}: {e}", adapter.name()))?;
    // Asked to stop, we stop the agent and then leave in good order.
    CHILD.store(child.id() as i32, Ordering::SeqCst);
    unsafe { for s in [libc::SIGTERM, libc::SIGHUP] { libc::signal(s, pass_on as *const () as libc::sighandler_t); } }
    Ok(child.wait()?.code().unwrap_or(1))
}
static CHILD: AtomicI32 = AtomicI32::new(0);
static ASKED: AtomicBool = AtomicBool::new(false);
extern "C" fn pass_on(s: i32) { ASKED.store(true, Ordering::SeqCst); unsafe { libc::kill(CHILD.load(Ordering::SeqCst), s); } }
fn status(c: &Client, a: &[String]) -> anyhow::Result<()> {
    c.ensure()?;
    let (agents, reqs) = (
        c.call("participants.list", json!({}))?,
        c.call(
            "requests.list",
            json!({"all": a.iter().any(|x| x == "--all")}),
        )?,
    );
    let clients = client::list(c)?;
    if a.iter().any(|x| x == "--json") {
        let mut status =
            json!({"schema_version": 1, "protocol": "em/0.3", "agents": agents, "requests": reqs});
        if !clients.is_empty() {
            status["clients"] = Value::Array(clients);
        }
        println!("{status}");
        return Ok(());
    }
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    println!("Agents");
    for g in agents.as_array().into_iter().flatten() {
        println!(
            "  {:<16} {:<8} {}",
            s(g, "name"),
            s(g, "host"),
            s(g, "state")
        );
    }
    client::print_status(&clients);
    let (you, rest): (Vec<_>, Vec<_>) = reqs
        .as_array()
        .into_iter()
        .flatten()
        .partition(|r| matches!(r["state"].as_str(), Some("escalated" | "uncertain")));
    for (title, l) in [
        ("Needs you: em retry ID, or em close ID", you),
        ("Requests", rest),
    ] {
        if !l.is_empty() {
            println!("\n{title}");
            for r in l {
                println!(
                    "  {}{} {:<9} {} → {}: {}",
                    s(r, "id"),
                    {
                        let (n, k) = (
                            r["attempt"].as_i64().unwrap_or(1),
                            r["findings_total"].as_i64().unwrap_or(0),
                        );
                        if k > 0 {
                            format!(" {n} {k}")
                        } else if n > 1 {
                            format!(" {n}")
                        } else {
                            String::new()
                        }
                    },
                    s(r, "state"),
                    s(r, "from"),
                    s(r, "to"),
                    r["parts"][0]["text"]
                        .as_str()
                        .unwrap_or("")
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(80)
                        .collect::<String>()
                );
                for f in r["findings"].as_array().into_iter().flatten() {
                    let note = f["note"].as_str().unwrap_or("");
                    println!(
                        "      {}{} {} {}",
                        s(r, "to"),
                        f["attempt"]
                            .as_i64()
                            .filter(|n| *n > 1)
                            .map(|n| format!(" (attempt {n})"))
                            .unwrap_or_default(),
                        if f["found"] == "not_done" {
                            "looked and says that it was not done:"
                        } else {
                            "looked and cannot tell:"
                        },
                        note.chars()
                            .map(|c| if c.is_control() { ' ' } else { c })
                            .take(400)
                            .collect::<String>()
                    );
                }
            }
        }
    }
    Ok(())
}
#[cfg(test)]
#[test] fn the_way_through_a_folder_is_seen_at_every_step() {
    use std::os::unix::fs::symlink; let d = std::env::temp_dir().join(format!("em-way-{}", std::process::id())); let (p, s) = (d.join("p"), d.join("s")); for x in [&p, &s] { std::fs::create_dir_all(x).unwrap(); } let real = std::fs::canonicalize(&p).unwrap();
    symlink(p.join("not-yet"), s.join("l0")).unwrap(); for n in 1..40 { symlink(s.join(format!("l{}", n - 1)), s.join(format!("l{n}"))).unwrap(); } symlink(".", s.join("a")).unwrap(); symlink("../s", p.join("out")).unwrap(); symlink("round", s.join("round")).unwrap(); symlink("../p/../s/x", s.join("back")).unwrap();
    let many = s.join("a/".repeat(32)); let t = std::time::Instant::now();
    for (x, through) in [(p.join("x"), true), (p.join("no/such"), true), (s.join("l0"), true), (s.join("l39"), true), (p.join("out/x"), true), (s.join("round"), true), (s.join("back"), true), (many.join("x"), false), (s.join("x"), false), (d.join("px"), false)] { assert_eq!(leads_through(&x, &real), through, "{}", x.display()); }
    assert!(t.elapsed().as_secs() < 5); std::fs::remove_dir_all(d).unwrap();
}
