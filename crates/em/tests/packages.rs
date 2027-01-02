//! Who may use whom. Each part can be replaced alone only as long as nothing reaches around the protocol.
use std::{collections::BTreeMap, process::Command};

#[test]
fn packages_use_only_what_they_may() {
    let o = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let all: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let list = all["packages"].as_array().unwrap();
    let broker = list.iter().find(|p| p["name"] == "em-broker").unwrap();
    for dep in broker["dependencies"].as_array().unwrap() {
        if dep["name"] == "libc" {
            assert_eq!(dep["kind"], "dev", "only the load example uses libc");
        }
    }
    assert!(broker["features"].get("test-clock").is_none());
    let app = list.iter().find(|p| p["name"] == "em").unwrap();
    let remote = app["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "em-remote")
        .unwrap();
    assert_eq!(remote["optional"], true);
    assert_eq!(
        app["features"]["remote"],
        serde_json::json!(["dep:em-remote"])
    );
    let tree = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "--locked",
            "-p",
            "em",
            "--edges",
            "normal,build",
            "--prefix",
            "none",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(tree.status.success());
    assert!(
        !String::from_utf8(tree.stdout)
            .unwrap()
            .lines()
            .any(|line| line.starts_with("em-remote "))
    );
    assert_eq!(
        app["features"]["remote-client"],
        serde_json::json!(["em-client/remote-client"])
    );
    // The optional graph may require downloads absent from a local-only build.
    #[cfg(feature = "remote-client")]
    remote_client_does_not_build_the_server();
    let ours = |n: &str| list.iter().any(|p| p["name"] == n);
    let uses: BTreeMap<&str, Vec<&str>> = list
        .iter()
        .map(|p| {
            (p["name"].as_str().unwrap(), {
                let mut l: Vec<_> = p["dependencies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|d| d["name"].as_str())
                    .filter(|n| ours(n))
                    .collect();
                l.sort();
                l.dedup();
                l
            })
        })
        .collect();
    let may: BTreeMap<&str, Vec<&str>> = [
        ("em-protocol", vec![]),
        ("em-clock", vec![]),
        ("em-peer", vec![]),
        ("em-broker", vec!["em-protocol"]),
        ("em-server", vec!["em-broker", "em-clock", "em-peer", "em-protocol"]),
        ("em-remote", vec!["em-broker", "em-clock", "em-protocol"]),
        ("em-client", vec!["em-clock", "em-protocol"]),
        ("em-tools", vec!["em-client", "em-protocol"]),
        ("em-adapter-agy", vec!["em-client"]),
        ("em-adapter-claude", vec!["em-client"]),
        ("em-adapter-codex", vec!["em-client"]),
        ("em-adapter-model", vec!["em-client"]),
        ("em-adapter-pi", vec!["em-client"]),
        ("em-adapter-mcp", vec!["em-client", "em-peer", "em-tools"]),
        (
            "em",
            vec![
                "em-adapter-agy",
                "em-adapter-claude",
                "em-adapter-codex",
                "em-adapter-mcp",
                "em-adapter-model",
                "em-adapter-pi",
                "em-client",
                "em-peer",
                "em-protocol",
                "em-remote",
                "em-server",
                "em-tools",
            ],
        ),
        ("em-interop", vec!["em-protocol"]),
    ]
    .into();
    assert_eq!(uses, may);
}
/// The names of products belong to their adapters and to the app that offers them.
#[test]
fn shared_packages_name_no_product() {
    fn check(dir: &std::path::Path) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let file = entry.unwrap();
            let path = file.path();
            if file.file_type().unwrap().is_dir() {
                check(&path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
            for (n, line) in text.lines().enumerate() {
                for product in ["claude", "codex", "anthropic", "openai", "antigravity", "sona"] {
                    assert!(!line.contains(product), "{}:{} names {product}", path.display(), n + 1);
                }
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for package in [
        "protocol",
        "clock",
        "peer",
        "broker",
        "server",
        "remote",
        "client",
        "tools",
        "adapter-mcp",
    ] {
        check(&root.join(package).join("src"));
    }
}
/// Nobody can set the time of the ordinary program. `clock.rs` finds the same word in the test build, so this looks for the right one.
#[cfg(not(feature = "test-clock"))]
#[test] fn the_ordinary_program_has_no_test_clock() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_em")).unwrap(); let word = b"EM_TEST_CLOCK"; assert!(!program.windows(word.len()).any(|w| w == word));
}
/// Debug assertions say nothing about who will use a program, and the flags for the compiler can optimise in any profile.
#[test] fn an_optimised_or_released_build_refuses_the_test_clock() {
    let check = |n: usize, more: &[&str], flags: &str| { let o = Command::new(env!("CARGO")).args(["check", "--offline", "--locked", "-p", "em-clock", "--target-dir", &format!("{}/refused-{n}", env!("CARGO_TARGET_TMPDIR"))]).args(more).env_remove("CARGO_ENCODED_RUSTFLAGS").env("RUSTFLAGS", flags).current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap(); (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned()) };
    let (release, set) = ("--release", ["--features", "test-clock"]); let all = |x: &[&'static str]| [x, &set].concat();
    let mut cases = vec![(vec![release], "", true), (vec![], "-O", true), (all(&[]), "", true), (all(&[]), "-C opt-level=0 -g", true), (all(&[release]), "", false), (all(&[release, "--config", "profile.release.debug-assertions=true"]), "", false), (all(&[release, "--config", "profile.release.opt-level=0"]), "", false), (all(&["--config", "profile.dev.opt-level=2"]), "", false)];
    for flags in ["-O", "-gO", "-C opt-level=3", "-Copt-level=s", "-C opt_level=1", "--codegen opt-level=2", "--codegen=opt-level=z"] { cases.push((all(&[]), flags, false)); }
    std::thread::scope(|s| for (n, (more, flags, ok)) in cases.iter().enumerate() { let check = &check; s.spawn(move || {
        let (built, said) = check(n, more, flags); assert_eq!(built, *ok, "{more:?} {flags}: {said}"); assert_eq!(said.contains("is for tests"), !ok, "{more:?} {flags}: {said}");
    }); });
}

#[cfg(feature = "remote-client")]
fn remote_client_does_not_build_the_server() {
    let client = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "--locked",
            "-p",
            "em",
            "--features",
            "remote-client",
            "--edges",
            "normal,build",
            "--prefix",
            "none",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(client.status.success());
    let graph = String::from_utf8(client.stdout).unwrap();
    assert!(graph.lines().any(|s| s.starts_with("aws-lc-rs ")));
    assert!(!graph.lines().any(|s| s.starts_with("em-remote ")));
}
