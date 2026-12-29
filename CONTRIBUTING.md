# Contributing

Elastic Message is a protocol first and a program second. Useful contributions, the most useful first:

1. **An exchange that goes wrong,** as a [trace](tests/behaviour/README.md) or as steps to repeat it.
2. **A page that made you guess.** Say what you guessed. That is a defect of the page.
3. **An implementation of your own:** [how](specs/14-implementing.md). Tell us, and we link to it.
4. **An adapter** for another agent program. Say for each claim whether you [saw it or read it](specs/adapters/README.md#evidence-marks).
5. Code for our broker.

## Review

Read [how decisions are made](GOVERNANCE.md). Use synthetic examples. Leave credentials, private conversations, customer data, and raw session logs out of issues, pull requests, and test fixtures. Describe any substantial AI assistance and how you checked the result.

## Rules

- **Protocol before code.** A change of behaviour starts with an issue, then the page, then a vector, then the broker: [how the protocol changes](specs/15-versioning.md#how-the-protocol-changes).
- **A rule counts only when a test fails without it.** Each has an identifier and a line in [the list](tests/coverage/README.md), with a way to break it. The measurement breaks it and looks.
- Nothing in the protocol names an editor, a model or a vendor. What concerns one agent program stays in its adapter.
- Nothing changes a person's configuration, answers a permission prompt or types into a terminal.
- Write short sentences. State what was measured, and what was not.
- No new dependency without a reason in the pull request.

## Test

```
cargo test
cargo build --release -p em-broker --example trace
python3 tests/conform --strict --driver target/release/examples/trace
python3 tests/behaviour/compare.py random target/release/examples/trace "node tests/behaviour/second/broker.mjs" 0 100
python3 tests/coverage/coverage.py         # everything above with every rule broken once; some minutes
```

You need Rust, Python 3.11 and Node 22, on macOS or Linux. On Linux also `nc` of OpenBSD, `script` and OpenSSH; `EM_TEST_DIR` can name a folder in memory for the tests. No test uses a model or your account. The scripts in `probes/` do; they are not needed.

After a change in `specs/`, `schemas/` or the tests, build the website again: [website/README.md](website/README.md).

## License of your contribution

What you send in for this project comes under [Apache-2.0](LICENSE), as its section 5 says, without further terms. You keep your copyright. That includes its patent grant: whoever uses your contribution may use the patents of yours that it needs.

Send only what you may give away: your own work, or work whose license allows it. Name the source and license of anything that is not yours, and do not change its notices. If your employer owns your work, ask there first.

Security problems do not belong in an issue: [SECURITY.md](SECURITY.md).

## Rust quality checks

Run `python3 .github/scripts/format.py origin/main` on a branch with the files staged. New Rust files must match rustfmt. For each changed legacy file the number of lines differing from rustfmt may stay level or decrease. This lets us format existing modules incrementally. When code moves, refresh any generated coverage links.

Run `cargo clippy --locked --workspace --all-targets -- -D clippy::correctness -D clippy::dbg_macro -D clippy::todo`. Other Clippy diagnostics are advisory. CI runs `cargo audit --file Cargo.lock` on pull requests, on main and weekly. The audit fails on known vulnerabilities and reports maintenance warnings separately.
