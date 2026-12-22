# Elastic Message

Elastic Message is an open protocol for messaging, request tracking, and interruption recovery across independent systems. It belongs to no vendor, editor, model, or programming language.

**Developer preview** · `em/0.2` · [Specification](specs/02-protocol.md) · [Implementer guide](specs/14-implementing.md) · [Conformance suite](tests/conform/README.md) · [Apache-2.0](LICENSE)

The protocol is a draft and will still change. Its first practical use is letting AI coding agents work together.

## Core concepts

**Delivery and resolution are separate.** A participant can receive a question, start on it, and stop before answering. The broker keeps the question open.

| Step | Exchange | What the broker tracks |
| --- | --- | --- |
| 1. Ask | A asks B, “Does the parser accept empty input?” | B owes A an answer. |
| 2. Confirm | B confirms that the question arrived. | Delivery is complete. The question stays open. |
| 3. Resume | B is interrupted and resumes the same conversation. | The broker restores the unanswered question. |
| 4. Reply | B answers, “Yes, it returns an empty tree.” | The reply closes the question. A owes nothing in return. |

[See the stored messages](examples/ask-and-reply.jsonl) · [Read the delivery and recovery rules](specs/03-delivery-and-obligations.md)

A task may change files or other external state. If the receiver stops after taking the task, the broker marks it `uncertain`. A person decides whether to retry or close it. The protocol cannot guarantee that an external action happens exactly once.

## Architecture

```
     Client applications                  Adapters
   CLI · IDE · dashboard          agents · services · tools
             │                               │
             ▼                               ▼
 ═════════════════ Elastic Message protocol ═════════════════
                            │
                            ▼
                          Broker
                            │
                            ▼
                         Storage
```

Client applications and adapters are independent participants. Each speaks the protocol directly to the broker, and neither goes through the other.

| Part | What it does |
| --- | --- |
| **Protocol** | Defines messages, who owes what, and what happens after an interruption |
| **Broker** | Keeps the rules and stores the state |
| **Adapter** | Connects one kind of program: delivers its messages and reports whether it is working or idle |
| **Client application** | Lets a person start participants, see open requests, and retry or close them |

[More about the architecture](specs/01-architecture.md)

## Protocol specification

| Page | Question it answers |
| --- | --- |
| [Messages and calls](specs/02-protocol.md) | What does a message look like, and what can be called? |
| [Delivery and obligations](specs/03-delivery-and-obligations.md) | How does a message arrive, and what keeps a request from being forgotten? |
| [Guarantees](specs/11-guarantees.md) | What is promised, and what is not? |
| [Broker behavior](specs/12-broker.md) | What happens at each call? |
| [Security](specs/04-security.md) | Who may do what? |
| [Versions](specs/15-versioning.md) | Which versions understand each other? |

## Implementing the protocol

You can build a message reader, an adapter, a client application, or a broker in any language. During the preview, both sides must use the [same protocol version](specs/15-versioning.md).

| Build | Start here | Check your work |
| --- | --- | --- |
| Message reader | [Message format](specs/02-protocol.md) and [JSON Schema](schemas/message.schema.json) | [Message cases](tests/messages/README.md) |
| Adapter | [What an adapter does](specs/adapters/README.md#what-an-adapter-does) and [security](specs/04-security.md) | [Interruption and recovery rules](specs/03-delivery-and-obligations.md#interruption) |
| Client application | [What a person sees](specs/13-view.md) and [the calls](specs/02-protocol.md#methods) | By hand |
| Broker | [Guarantees](specs/11-guarantees.md) and [behavior at each call](specs/12-broker.md) | [Conformance suite](tests/conform/README.md) |

## Reference implementation

This repository holds a broker, a command-line client application, and adapters, all built into one program, `em`. It runs on **macOS**.

```sh
cargo build --locked --release -p em
```

[Start two agents and let them talk](crates/README.md#try-it) · [How it is built](crates/README.md)

The broker stores messages locally in plain text. See the [security model](specs/04-security.md) before sharing sensitive information.

## Conformance

One file tests a broker or message reader in any language. It needs Python 3.9 or newer. Try it with the included JavaScript broker, which also needs Node.js 22 or newer.

```sh
python3 website/public/em-conform \
  --driver "node tests/behaviour/second/broker.mjs"
```

Expect `PARTIAL` in several areas. This means no tested rule failed, but some rules remain unchecked. To test your own broker, replace the Node.js command with a [driver](tests/behaviour/README.md) that reads one JSON call per line and writes one response per line.

The [coverage report](tests/coverage/REPORT.md) lists every requirement and its tests. It keeps apart what is verified for the reference broker and what any implementation can test.

## Ecosystem

[Programs that speak Elastic Message](ECOSYSTEM.md): brokers, adapters, and applications. The protocol depends on none of them.

## Contributing

We’re looking for independent implementations. If you have to guess how a call should behave, please share the smallest exchange that exposes the ambiguity. See [Contributing](CONTRIBUTING.md) for the development setup, the [testing guide](tests/README.md) for all checks, and [Security](SECURITY.md) for private reports.

<details>
<summary>Explore the design, experiments, and roadmap</summary>

- [Overview](specs/00-overview.md) · [Storage schema](schemas/broker.sql) · [Examples](examples/)
- [Interoperability](specs/06-interop.md) · [Protocol comparisons](specs/protocols/README.md)
- [Evaluation plan](specs/07-evaluation.md) · [Agent trials](probes/NATIVE.md) · [Shared coding assignment](probes/STAGE3.md)
- [Failure simulations](probes/HARDENING.md) · [Second broker comparison](probes/SECOND-BROKER.md)
- [Roadmap](specs/08-roadmap.md) · [Open questions](specs/09-open-questions.md)

</details>

## License

The protocol, reference implementations, documentation, tests, and website are licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) for attribution. The [third-party schemas](tests/official/README.md) and [Inter font](website/public/Inter-LICENSE.txt) retain their own licenses.
