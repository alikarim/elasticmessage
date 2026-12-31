//! A checkout changes the host's files without changing its messaging project.
mod world;
use std::{fs, path::Path, process::Command};
use world::*;

fn git(root: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid"
            ])
            .args(args)
            .status()
            .unwrap()
            .success()
    );
}

fn setup(w: &World) {
    let root = w.file("proj");
    git(&root, &["init", "-q"]);
    git(&root, &["commit", "--allow-empty", "-qm", "base"]);
    git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            "../linked tree",
            "HEAD",
        ],
    );
}

#[test]
fn the_four_hosts_and_codex_server_start_in_the_registered_checkout() {
    let mut w = World::with_codex_server("worktree_codex_server");
    setup(&w);
    let root = w.file("proj").canonicalize().unwrap();
    let tree = w.file("linked tree").canonicalize().unwrap();
    for (name, host) in [("a", "claude"), ("b", "agy"), ("c", "pi"), ("d", "codex")] {
        w.launch(
            host,
            name,
            &["--worktree", "../linked tree", "--resume-or-new"],
        );
        assert_eq!(Path::new(w.run(name, "pwd -P").trim()), tree);
        let status = w.status();
        let a = status["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .unwrap();
        assert_eq!(a["project"], root.to_str().unwrap());
    }
    assert_eq!(
        Path::new(fs::read_to_string(w.file("d.server")).unwrap().trim()),
        tree
    );
    assert!(
        w.tool("a", "ask", serde_json::json!({"to":"b","text":"Ready?"}))
            .starts_with("msg_")
    );
}

#[test]
fn wrong_checkout_is_rejected_before_opening_a_session() {
    let w = World::new();
    setup(&w);
    fs::create_dir(w.file("linked tree/sub")).unwrap();
    git(&w.dir, &["clone", "-q", "proj", "other"]);
    for dir in ["", ".", "../other", "../linked tree/sub", "../missing"] {
        let out = Command::new(EM)
            .current_dir(w.file("proj"))
            .args([
                "--home",
                &w.home(),
                "run",
                "claude",
                "--name",
                "a",
                "--worktree",
                dir,
            ])
            .env("GIT_DIR", w.file("proj/.git"))
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("linked Git worktree"),
            "{dir}: {err}"
        );
        assert!(!w.file("h/broker.pid").exists());
    }
}

#[test]
fn claude_cannot_select_a_second_worktree() {
    let w = World::new();
    setup(&w);
    for flag in [
        "--worktree",
        "--worktree=one",
        "-w",
        "-wfoo",
        "--cwd",
        "--cd",
    ] {
        let out = Command::new(EM)
            .current_dir(w.file("proj"))
            .args([
                "--home",
                &w.home(),
                "run",
                "claude",
                "--name",
                "a",
                "--worktree",
                "../linked tree",
                "--",
                flag,
            ])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("choose the host directory only once"),
            "{flag}: {err}"
        );
        assert!(!w.file("h/broker.pid").exists());
    }
}

// The host fixture invokes this test binary for its app-server process.
#[test]
fn worktree_codex_server() {
    let Some(sock) = std::env::var_os("CODEX_STAND_IN") else {
        return;
    };
    let mut file = std::env::var_os("AGENT").unwrap();
    file.push(".server");
    fs::write(file, std::env::current_dir().unwrap().to_str().unwrap()).unwrap();
    let socket = std::os::unix::net::UnixListener::bind(sock).unwrap();
    let _ = socket.accept();
    std::thread::sleep(std::time::Duration::from_secs(15));
}

#[test]
fn a_resumed_worker_talks_to_the_original_checkout() {
    let mut w = World::new();
    setup(&w);
    w.start("a", &[]);
    let args = ["--worktree", "../linked tree", "--resume-or-new"];
    w.start("b", &args);
    let question = id(&w.tool(
        "a",
        "ask",
        serde_json::json!({"to":"b","text":"Which checkout?"}),
    ));
    assert!(w.hook("b", "tool").contains("Which checkout?"));
    unsafe {
        libc::kill(w.launcher("b"), libc::SIGKILL);
    }
    assert!(until(5, || w.agent("b") == "gone"));
    w.start("b", &args);
    assert_eq!(
        Path::new(w.run("b", "pwd -P").trim()),
        w.file("linked tree").canonicalize().unwrap()
    );
    assert!(
        w.tool("b", "inbox", serde_json::json!({}))
            .contains("Which checkout?")
    );
    w.tool(
        "b",
        "answer",
        serde_json::json!({"id":question,"text":"Linked"}),
    );
    assert_eq!(w.status()["requests"][0]["state"], "answered");
}
