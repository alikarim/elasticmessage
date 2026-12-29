use std::process::Command;

#[test]
fn errors_are_distinct_from_help() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_em"))
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        &["unknown"][..],
        &["retry"],
        &["retry", "--", "--help"],
        &["close", "../invalid"],
        &["close", "msg", "-1"],
        &["status", "--bad"],
    ] {
        assert_eq!(run(args).status.code(), Some(2));
    }
    let version = run(&["--version"]);
    assert!(version.status.success());
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .contains("em/0.3")
    );
    for name in ["/tmp/path", "..", "a/b", "user", "broker"] {
        assert!(!run(&["mcp", "--as", name]).status.success());
    }
}
