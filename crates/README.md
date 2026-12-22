# The reference implementation

A broker, adapters for two agent programs, and a command-line client application, written in Rust for macOS. The [protocol](../specs/02-protocol.md) does not depend on anything here.

## Try it

You need Rust, and both agent programs installed and signed in. Live sessions use your provider accounts.

**Build once** from the repository root.

```sh
cargo build --locked --release -p em
```

**Terminal 1**: start Claude Code.

```sh
./target/release/em run claude --name dev
```

**Terminal 2**: start Codex from the same directory.

```sh
./target/release/em run codex --name reviewer
```

In Claude Code, try this prompt.

> Ask reviewer which crates are listed in the root Cargo.toml.

**Terminal 3 (optional)**: see which agents are running and who owes a reply.

```sh
./target/release/em status
```

By default, agents can exchange questions and notes. To let one give tasks to another, use [`--tasks-from`](../specs/05-interfaces.md) when starting the receiving agent.

`em run claude` is a command of the client application, not of the protocol. It starts Claude Code with its adapter; from then on the adapter talks to the broker itself. Another application may start agents in its own way.
