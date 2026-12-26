//! The offline conformance run is part of `cargo test`: 15 protocols, no Docker. SSH needs the programs of OpenSSH, `sshd` too.
use std::process::Command;
#[test]
fn fifteen_protocols_keep_content_identical() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let o = Command::new(env!("CARGO_BIN_EXE_em-interop")).args(["40", "3"]).current_dir(root).env_remove("EM_BROKERS").output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
}
