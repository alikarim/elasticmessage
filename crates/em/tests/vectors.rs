//! The behaviour vectors (tests/behaviour) against this broker. Any other broker can be put to the same questions.
use std::{path::Path, process::Command};

#[test] fn every_vector_is_answered_as_recorded() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let driver = std::env::current_exe().unwrap().parent().unwrap().join("../examples/trace");
    // Built here: `cargo test --test vectors` alone would leave an old driver in place, and test that one.
    let mut build = Command::new(env!("CARGO")); build.args(["build", "-q", "--offline", "-p", "em", "--example", "trace"]).current_dir(&root);
    if !cfg!(debug_assertions) { build.arg("--release"); }
    assert!(build.status().unwrap().success());
    let o = Command::new("python3").args(["-B", "tests/conform", "--strict", "--report", "/dev/null", "--driver"]).arg(&driver).current_dir(&root).output().unwrap();
    assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}
