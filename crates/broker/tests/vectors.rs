//! The behaviour vectors (tests/behaviour) against this broker. Any other broker can be put to the same questions.
use std::{path::Path, process::Command};

#[test] fn every_vector_is_answered_as_recorded() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Built here: `cargo test --test vectors` alone would leave an old driver in place, and test that one.
    let mut build = Command::new(env!("CARGO")); build.args(["build", "-q", "--offline", "-p", "em-broker", "--example", "trace", "--message-format", "json"]).current_dir(&root);
    if !cfg!(debug_assertions) { build.arg("--release"); }
    let built = build.output().unwrap(); assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    // Cargo says where it put the program. The folders differ between its versions.
    let driver = String::from_utf8(built.stdout).unwrap().lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).find_map(|m| m["executable"].as_str().filter(|_| m["target"]["name"] == "trace").map(String::from)).expect("cargo names the driver");
    let o = Command::new("python3").args(["-B", "tests/conform", "--strict", "--report", "/dev/null", "--driver"]).arg(&driver).current_dir(&root).output().unwrap();
    assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}
