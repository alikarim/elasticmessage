//! Who may use whom. Each part can be replaced alone only as long as nothing reaches around the protocol.
use std::{collections::BTreeMap, process::Command};

#[test] fn packages_use_only_what_they_may() {
    let o = Command::new(env!("CARGO")).args(["metadata", "--offline", "--no-deps", "--format-version", "1"]).current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    let all: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap(); let list = all["packages"].as_array().unwrap(); let ours = |n: &str| list.iter().any(|p| p["name"] == n);
    let uses: BTreeMap<&str, Vec<&str>> = list.iter().map(|p| (p["name"].as_str().unwrap(), { let mut l: Vec<_> = p["dependencies"].as_array().unwrap().iter().filter_map(|d| d["name"].as_str()).filter(|n| ours(n)).collect(); l.sort(); l.dedup(); l })).collect();
    let may: BTreeMap<&str, Vec<&str>> = [
        ("em-protocol", vec![]),
        ("em-clock", vec![]),
        ("em-broker", vec!["em-clock", "em-protocol"]),
        ("em-client", vec!["em-clock", "em-protocol"]),
        ("em-tools", vec!["em-client", "em-protocol"]),
        ("em-adapter-claude", vec!["em-client"]),
        ("em-adapter-codex", vec!["em-client"]),
        ("em", vec!["em-adapter-claude", "em-adapter-codex", "em-broker", "em-client", "em-tools"]),
        ("em-interop", vec!["em-protocol"]),
    ].into();
    assert_eq!(uses, may);
}
/// The names of products belong to their adapters and to the app that offers them.
#[test] fn protocol_broker_client_and_tools_name_no_product() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for p in ["protocol", "clock", "broker", "client", "tools"] { for f in std::fs::read_dir(root.join(p).join("src")).unwrap() {
        let f = f.unwrap().path(); let t = std::fs::read_to_string(&f).unwrap().to_lowercase();
        for (n, l) in t.lines().enumerate() { for x in ["claude", "codex", "anthropic", "openai", "sona"] { assert!(!l.contains(x), "{}:{} names {x}", f.display(), n + 1); } }
    } }
}
/// Nobody can set the time of the ordinary program. `clock.rs` finds the same word in the test build, so this looks for the right one.
#[cfg(not(feature = "test-clock"))]
#[test] fn the_ordinary_program_has_no_test_clock() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_em")).unwrap(); let word = b"EM_TEST_CLOCK"; assert!(!program.windows(word.len()).any(|w| w == word));
}
