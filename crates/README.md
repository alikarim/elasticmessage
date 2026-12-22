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

## Packages

| Package | Holds | Uses |
|---|---|---|
| [`em-protocol`](protocol/src/lib.rs) | Messages, checks, hash, refusal reasons, error numbers, version | nothing of ours |
| [`em-broker`](broker/src/broker.rs) | Rules, store, socket server, who is calling | protocol |
| [`em-client`](client/src/lib.rs) | The client SDK: calls, waiting, sessions, starting a broker, what an adapter offers | protocol |
| [`em-tools`](tools/src/lib.rs) | The tools an agent calls, over MCP | protocol, client |
| [`em-adapter-claude`](adapter-claude/src/lib.rs) | Claude Code | client |
| [`em-adapter-codex`](adapter-codex/src/lib.rs) | Codex | client |
| [`em`](em/src/main.rs) | The command-line app, and the one executable with all parts inside | all of the above |
| [`em-interop`](interop/src/main.rs) | The test of translations between protocols | protocol |

**Nothing but `em` uses the broker's package.** Everybody else reaches the broker through the protocol. [A test](em/tests/packages.rs) reads the dependencies from Cargo, and checks that the shared packages name no product.

The app tells the SDK which command starts a broker, and tells the adapters which commands their hosts call back. That is why one executable can hold all parts although none of them knows it.

**What other programs rely on** is written down in [relied-on.txt](em/tests/relied-on.txt): the commands, their output, and what the agents are started with. A change there is made on purpose or not at all.

## Add an adapter

In Rust: implement [`Adapter`](client/src/adapter.rs) in a package of its own and add it to the list in `em`. In any other language: use [the protocol](../specs/02-protocol.md#methods); nothing here is needed.

## Known debts

**Long messages and Claude Code.** Claude Code passes at most 10,000 characters from a hook to the model. Above that, the model gets the first 2,000 and the path of a file.

- The broker gathers at most 9,500 characters. That number was chosen for this one host, although how much one take gives is [each broker's own choice](../specs/12-broker.md#left-to-each-broker).
- It does not protect either. An answer to a question asked back comes together with the original request, as one item. Measured with 8,000 characters each: 16,885 in one take.
- A broker that gives everything at once keeps to the protocol, and would exceed the limit as well.

So the limit belongs into the Claude Code adapter, and the protocol needs no change. Not done yet.
