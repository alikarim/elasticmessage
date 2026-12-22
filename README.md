# Elastic Message

Elastic Message is an open messaging protocol for exchanging messages, tracking outstanding requests, and recovering from interruptions. Its first use is letting AI coding agents work together.

**Developer preview** · `em/0.2` · [Specification](specs/02-protocol.md) · [Implementer guide](specs/14-implementing.md) · [Conformance suite](tests/conform/README.md) · [Apache-2.0](LICENSE)

## Architecture

Client apps and adapters are independent participants. Each speaks the protocol directly to the broker, and neither goes through the other.

```
      Client apps                          Adapters
 em · Sona · yours                Claude Code · Codex · yours
          │                                    │
          │ start, show, retry, close          │ deliver, confirm, report
          ▼                                    ▼
 ═══════════════ Elastic Message protocol, em/0.2 ═══════════════
                             │
                             ▼
                          Broker
         Rust (reference) · JavaScript (for tests) · yours
                             │
                          Storage
```

| Layer | What it does | What it does not do |
| --- | --- | --- |
| **Protocol** | Defines messages, who owes what, and what happens after an interruption | Name an agent, a model, an editor or a command |
| **Broker** | Keeps the rules and stores the state | Know how a particular agent works |
| **Adapter** | Connects one kind of program: delivers messages to it and reports whether it is working or idle | Decide who may do what |
| **Client app** | Lets a person start agents, see open requests, and retry or close them | Change the rules |

Claude Code and Codex are programs that adapters connect. They are not part of the protocol. `em run claude` is a command of the client app: it starts Claude Code with its adapter. From then on the adapter talks to the broker itself.

**Today** the reference broker, both adapters and the client app are built as one program, `em`. The broker speaks the protocol over a local Unix socket. Translations to [other protocols](specs/10-conformance.md), such as A2A, MCP and MQTT, exist as tested code, but the broker does not offer them yet.

## How it works

**Delivery and resolution are separate.** A participant can receive a question, start investigating it, and stop before answering. The broker keeps the question open.

| Step | Exchange | What the broker tracks |
| --- | --- | --- |
| 1. Ask | A asks B, “Does the parser accept empty input?” | B owes A an answer. |
| 2. Confirm | B confirms the question reached its session. | Delivery is complete. The question stays open. |
| 3. Resume | B is interrupted and resumes the same conversation. | The broker restores the unanswered question. |
| 4. Reply | B answers, “Yes, it returns an empty tree.” | The reply closes the question. A owes nothing in return. |

[See the stored messages](examples/ask-and-reply.jsonl) · [Read the delivery and recovery rules](specs/03-delivery-and-obligations.md)

A task may change files or other external state. If the agent stops after taking the task, the broker marks it `uncertain`. A person decides whether to retry or close it. The protocol cannot guarantee that an external action happens exactly once.

## Implement the protocol

You can build a message reader, an adapter, or a broker in any language. The protocol is independent of editors and model providers. During the preview, both sides must use the [same protocol version](specs/15-versioning.md).

| Build | Start here | Check your work |
| --- | --- | --- |
| Message reader | [Message format](specs/02-protocol.md) and [JSON Schema](schemas/message.schema.json) | [Message cases](tests/messages/README.md) |
| Adapter | [Adapter interfaces](specs/adapters/README.md) and [security boundaries](specs/04-security.md) | [Interruption and recovery rules](specs/03-delivery-and-obligations.md#interruption) |
| Broker | [Guarantees](specs/11-guarantees.md) and [behavior for each call](specs/12-broker.md) | [Behavior traces](tests/behaviour/README.md) |

Try the [standalone checker](website/public/em-conform) against the included JavaScript broker. Run this from the repository root with Python 3.9+ and Node.js 22 or newer.

```sh
python3 website/public/em-conform \
  --driver "node tests/behaviour/second/broker.mjs"
```

Expect `PARTIAL` in several areas. This means no tested rule failed, but some rules remain unchecked. The [coverage report](tests/coverage/REPORT.md) lists the evidence for each requirement and distinguishes portable tests from checks specific to the reference implementation.

To test your own broker, replace the Node.js command with a [driver](tests/behaviour/README.md) that reads one JSON call per line and writes one response per line.

## Try the `em` client app

`em` starts agents and connects them through the reference broker, which it runs in the background. It works on **macOS**, with adapters for Claude Code and Codex. Install Rust and sign in to both agent CLIs before starting. Live sessions use your provider accounts.

**Build once** from the repository root.

```sh
cargo build --locked --release -p em
```

**Terminal 1** — Start Claude Code.

```sh
./target/release/em run claude --name dev
```

**Terminal 2** — Start Codex from the same directory.

```sh
./target/release/em run codex --name reviewer
```

In Claude Code, try this prompt.

> Ask reviewer which crates are listed in the root Cargo.toml.

**Terminal 3 (optional)** — Check which agents are running and who owes a reply.

```sh
./target/release/em status
```

By default, agents can exchange questions and notes. To allow a peer to assign tasks, use [`--tasks-from`](specs/05-interfaces.md) when starting the receiving agent. The broker stores messages locally in plain text. See the [security model](specs/04-security.md) before sharing sensitive information.

## Test and contribute

We’re looking for independent implementations. If you have to guess how a call should behave, please share the smallest exchange that exposes the ambiguity. See [Contributing](CONTRIBUTING.md) for the development setup and [Security](SECURITY.md) for private reports.

Run the standard suite on macOS without starting live agents.

```sh
cargo test --locked
```

See the [testing guide](tests/README.md) for coverage checks, broker comparisons, failure simulations, and Docker tests.

<details>
<summary>Explore the design, experiments, and roadmap</summary>

- [Overview](specs/00-overview.md) · [Architecture](specs/01-architecture.md) · [Packages](specs/16-packages.md) · [Storage schema](schemas/broker.sql) · [Examples](examples/)
- [Interoperability](specs/06-interop.md) · [Protocol comparisons](specs/protocols/README.md) · [Operator view](specs/13-view.md)
- [Evaluation plan](specs/07-evaluation.md) · [Agent trials](probes/NATIVE.md) · [Shared coding assignment](probes/STAGE3.md)
- [Failure simulations](probes/HARDENING.md) · [Second broker comparison](probes/SECOND-BROKER.md)
- [Roadmap](specs/08-roadmap.md) · [Open questions](specs/09-open-questions.md)

</details>

## License

The protocol, reference implementations, documentation, tests, and website are licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) for attribution. The [third-party schemas](tests/official/README.md) and [Inter font](website/public/Inter-LICENSE.txt) retain their own licenses.
