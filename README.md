# Elastic Message

Elastic Message is an open protocol for reliable communication between independent systems. It tracks who owes a reply, separates delivery from completion, and defines what happens after an interruption.

> **Who still owes what to whom, and what is safe to do next?**

**Developer preview** · `em/0.3` · [Website](https://elasticmessage.com/) · [Common questions](specs/16-questions.md) · [Specification](specs/02-protocol.md) · [Implementer guide](specs/14-implementing.md) · [Conformance suite](tests/conform/README.md) · [Apache-2.0](LICENSE)

Any application or service can take part, and anyone can implement the protocol. The reference broker runs locally on macOS and Linux and requires no Elastic Message account. The adapters available today connect AI coding agents, which is where the protocol has been tried so far.

| Works today | Not yet |
| --- | --- |
| A local broker for one person, on macOS or Linux | Communication between machines, and other operating systems |
| [Adapters](specs/adapters/README.md) for four coding agents: Claude Code, Codex, Antigravity, and Pi. Optional [local and server models](#desktop-integration). [Other programs that use MCP servers](specs/adapters/mcp.md), with limits | Adapters for services |
| Translation to and from [18 protocols and transports](#protocols-and-transports), in the test suite | Other ready-made bridges, and tests of these translations with another vendor’s program |

We have tested each situation with real agents [only a few times](probes/NATIVE.md), often fewer than ten. We do not know yet how often it fails in daily use. We compared four ways in [100 trials](probes/COMPARISON.md), 80 of them planned with an interruption. In its 25, made with `em/0.2`, Elastic Message repeated no work and forgot no request, but it used the most tokens and asked the person most often.

## The problem

A shop asks a warehouse to send an order. The warehouse takes the task and starts. Then its program stops, before it reports anything. Now nobody knows:

| Question | What Elastic Message does |
| --- | --- |
| Did the request arrive? | Records when it was confirmed as shown |
| Is an answer still owed? | Keeps the request open until it is answered, declined, cancelled, out of time, or closed by a person |
| Was the work done? | Says that this is uncertain, and asks the receiver to look |
| Should it be done again? | Does not repeat by itself a task that may have begun. If the receiver does not find it done, a person decides |

A queue answers the first question. The others are usually left to each application. Elastic Message puts them into the protocol, so that independent programs treat them the same way.

The shop and the warehouse are made up, to show the idea. No such integration exists yet.

## See it

![Claude Code gives Codex a task, Codex is killed halfway, looks at what was done, and the task is given back](probes/demo/demo.gif)

A real run with Claude Code and Codex, with waiting time shortened. The invoices are made up: a small script only writes them to a list. After an interruption, Elastic Message does not hand the task out again by itself. It asks the agent to look first, and a person decides; in the film, a script does what the person would. [How the film was made, and what it does not show](probes/demo/README.md)

## Core concepts

### Delivery is not completion

A participant can receive a question, start on it, and stop before answering. The broker keeps the question open.

| Step | Exchange | What the broker tracks |
| --- | --- | --- |
| 1. Ask | The shop asks, “Is order 4711 ready to ship?” | The warehouse owes the shop an answer. |
| 2. Confirm | The warehouse confirms that the question arrived. | Delivery is complete. The question stays open. |
| 3. Resume | The warehouse is interrupted and resumes the same conversation. | The broker restores the unanswered question. |
| 4. Reply | The warehouse answers, “Yes, it was packed today.” | The reply closes the question. The shop owes nothing in return. |

[See the stored messages](examples/shop-and-warehouse.jsonl) · [Read the delivery and recovery rules](specs/03-delivery-and-obligations.md)

### A question and a task recover differently

Answering a question twice does little harm. Sending an order twice does. So the sender says which one it is.

| Kind | Creates | If the receiver is interrupted after it was shown |
| --- | --- | --- |
| `inform`: a note | Nothing owed | Nothing more happens |
| `ask`: a question that changes nothing | An answer is owed | The same conversation gets it again. If another one returns, a person decides |
| `task`: work that may change something | A result is owed | It becomes `uncertain`. The receiver is asked to look whether the work was done. If it was, that closes the task. If not, or if it cannot tell, a person decides whether to give it back or close it |

Suppose a worker writes a build artifact and exits before reporting success. When it returns, it can check the artifact and report `done` without rebuilding. If you [give the task back](specs/12-broker.md#the-person-gives-it-back), the request keeps its ID and the attempt number increases.

A delivery claim lasts five seconds. Its expiry allows another delivery attempt to the receiver. It grants no file lock and does not transfer the task to another worker. A [client receipt](specs/client-participants.md#recovering-a-lost-response) can tell you whether the broker stored a message. To check an external action, look for evidence in the system that performed it. Elastic Message cannot guarantee exactly-once execution there.

### Three time limits

The sender can set each of them, or none.

| Limit | Until when |
| --- | --- |
| Delivery | the message has to be shown |
| Start | the work may begin |
| Outcome | a result is useful |

A limit that passes does not stop work that has already begun.

### When it helps, and when it is too much

It fits requests that take time, can be interrupted, and must not be repeated blindly. For a call that is answered at once, or a notice that needs no answer, it is more than you need. It does not replace a queue, a workflow engine, A2A, or MCP: [Common questions](specs/16-questions.md#how-does-it-compare) says what each of them does well.

## Architecture

![Clients and adapters speak em/0.3 to the server. Its broker tracks obligations in durable storage.](website/public/architecture.svg)

A **client** connects to the server. A **participant** is the identity under which a client sends and receives messages. An observer needs no participant name.

| Layer | What it does |
| --- | --- |
| **Protocol** | Defines messages, delivery, who owes what and what happens after an interruption |
| **Server** | Authenticates callers and enforces permissions. Its broker tracks obligations and persists the results |
| **Client** | Shows state or acts for an authorized participant. An adapter brings messages into a program and confirms delivery |

[More about the architecture](specs/01-architecture.md)

## Protocols and transports

The [interoperability suite](specs/10-conformance.md) tests **18 integrations**, each to and from every other: **306 directional pairs**. The reference broker itself listens on a local Unix socket.

![Eighteen protocols and transports around Elastic Message. Any of them can be the source or the destination. The table below names them.](website/public/protocols.svg)

On pull requests and pushes to main, [GitHub Actions](.github/workflows/interop.yml) tests all 306 directional pairs across 18 formats and transports. Docker runs NATS, RabbitMQ, and Kafka.

| How the message travels | Tested integrations |
| --- | --- |
| Translated into the protocol’s own fields (6) | CloudEvents, gRPC, A2A, MCP, ACP, AG-UI |
| Carried as EM JSON (12) | Unix socket, stdio, HTTP, SSE, WebSocket, webhook, MQTT, NATS, AMQP (RabbitMQ), Kafka, SSH, FTP |

For example, the suite decodes an MCP message into EM, carries it over Kafka, and checks that the resulting EM message has the original hash. This project supplies both endpoints for the pair tests. Separate [SDK tests](tests/README.md#official-sdk-round-trips) send messages through the official A2A and MCP Python SDKs using local echo handlers. Compatibility with hosted agents remains untested. A2A rejects local file paths, and only A2A, MCP, and ACP transfer file contents.

[Run the interoperability tests](tests/README.md#interoperability) · [Explore the mappings](specs/protocols/translation.md)

## Protocol specification

The protocol defines messages, receipt and obligations. The server authenticates clients and enforces permissions. A client can observe without a name or send under an authorized participant name.

| Page | Question it answers |
| --- | --- |
| [Architecture](specs/01-architecture.md) | What belongs to the protocol, server and client? |
| [Messages and calls](specs/02-protocol.md) | What does a message look like, and what can be called? |
| [Delivery and obligations](specs/03-delivery-and-obligations.md) | Who confirms delivery, who reads history, and who owes an answer? |
| [Guarantees](specs/11-guarantees.md) | What is promised, and what is not? |
| [Broker behavior](specs/12-broker.md) | What happens at each call? |
| [Versions](specs/15-versioning.md) | Which versions understand each other? |
| [Conformance](specs/10-conformance.md) | What do the interoperability tests check? |

## Reference local server (`em`)

| Page | Question it answers |
| --- | --- |
| [Security](specs/04-security.md) | How does the local server identify callers? |
| [Commands and tools](specs/05-interfaces.md) | How do I start a session or connect an adapter? |
| [Client participants](specs/client-participants.md) | How can a program send under its own name with `message.send`? |
| [Local observers](specs/local-observers.md) | How can a supervisor observe changes and find an offline participant? |

## Implementing the protocol

You can build a message reader, an adapter, a client application, or a broker in any language. During the preview, both sides must use the [same protocol version](specs/15-versioning.md).

| Build | Start here | Check your work |
| --- | --- | --- |
| Message reader | [Message format](specs/02-protocol.md) and [JSON Schema](schemas/message.schema.json) | [Message cases](tests/messages/README.md) |
| Adapter | [What an adapter does](specs/adapters/README.md#what-an-adapter-does) and [security](specs/04-security.md) | [Interruption and recovery rules](specs/03-delivery-and-obligations.md#interruption) |
| Client application | [What a person sees](specs/13-view.md) and [the calls](specs/02-protocol.md#methods) | By hand |
| Broker | [Guarantees](specs/11-guarantees.md) and [behavior at each call](specs/12-broker.md) | [Conformance suite](tests/conform/README.md) |

## Reference implementation

This repository holds a broker, a command-line client application, and adapters, all built into one program, `em`. It runs on **macOS** and **Linux**. The adapters were tried with live agents on macOS only.

```sh
cargo build --locked --release -p em
```

[Start two agents and let them talk](crates/README.md#try-it) · [Tell an agent what its goal is](specs/05-interfaces.md#what-an-agent-is-there-for) · [How it is built](crates/README.md)

Your coding agent can help you set it up: copy the folder [`skills/elastic-message`](skills/elastic-message/SKILL.md) into your project, to `.agents/skills/` for Codex or `.claude/skills/` for Claude Code. You start the agents yourself.

### Managed rooms

Build with `--features remote-client` to observe a managed room, recover history sends or supervise a foreground agent over TLS 1.3. This opt-in build requires CMake. See [remote profiles, trust and recovery](crates/client/REMOTE.md).

### Desktop integration

The optional `model` and `server` adapters use Node and a trusted companion program, `model-agent.mjs`, installed beside `em` by the desktop application. They take `-- --config /absolute/path/to/config` after the usual launch options. The companion controls inference, endpoint credentials and conversation history. The adapter provides messaging tools and refreshes the current brief on each turn. On context recovery it can supply metadata for up to eight visible open requests. A configured remote endpoint sees the prompts sent to it.

Use [`--worktree DIR`](specs/05-interfaces.md#work-in-a-linked-git-checkout) to start Claude Code, Codex, Antigravity or Pi in an existing linked Git checkout while keeping the original messaging project.

Use [`--brief FILE`](specs/05-interfaces.md#what-an-agent-is-there-for) to give an agent a standing objective. The default limit is 3,000 characters. Set `EM_EXTENDED_BRIEF=1` for a launch that needs up to 12,000 characters. This also applies to the one-shot `FILE.now` update.

A local supervisor can [watch for changes](specs/local-observers.md) with `changes.wait` and look up an offline participant’s optional `--reach` route. Try the [read-only Python observer](skills/elastic-message/scripts/observer.py) with `--once` to inspect an existing broker. The supervisor decides whom to notify. The broker makes no outbound calls and leaves interrupted work for review.

A local client can [pair with the broker](specs/client-participants.md) to ask questions, send notices and cancel its own questions in one project. Run `em client allow REQUEST` in your terminal and check the process and project before confirming. The client reads replies from history. It cannot issue tasks or approve work. `em status` shows its PID or an offline route. Use `em client revoke NAME PROJECT` to withdraw access and stop new notes. To use the absolute project path from `em status` verbatim, run `em client revoke --exact NAME PROJECT`.

A desktop application may set `EM_COMPOSER` for one launch to let a person send a question, update or task through that agent. The launcher connects to a loopback listener, exchanges one-use credentials and removes the setting before starting child programs. The broker identifies the launcher and applies the usual task permissions. A receipt confirms the send, not an answer. This optional channel provides no shell or file operations and assumes the same trusted OS account as the broker.

[Adapter tests](crates/em/tests/processes.rs) use stand-ins for host programs. The [composer matrix](crates/em/tests/world/composer.rs) checks all 30 directions among Claude, Codex, Pi, Antigravity, model and server launchers. The [live probes](probes/NATIVE.md) describe what was checked with real agents. [Antigravity](specs/adapters/agy.md) can lose changes to a brief when the host shortens its conversation.

The broker stores messages in a local SQLite database, without encryption. See the [security model](specs/04-security.md) before sharing sensitive information.

The [reference broker](crates/README.md) serves up to 128 simultaneous socket connections. It allows 1 MiB per request before the newline, 30 seconds to read a request, a 30-second write timeout, and up to 300 seconds per delivery wait.

## Conformance

One file tests a broker or message reader in any language. It needs Python 3.9 or newer. Try it with the included JavaScript broker, which also needs Node.js 22 or newer.

```sh
python3 website/public/em-conform \
  --driver "node tests/behaviour/second/broker.mjs"
```

Expect `PARTIAL` in several areas. It means that every rule this file can test has passed. The others cannot be tested by asking a broker, or have no portable test yet; the coverage report below shows how each one is checked. To test your own broker, replace the Node.js command with a [driver](tests/behaviour/README.md) that reads one JSON call per line and writes one response per line.

The [Rust and JavaScript comparison](probes/SECOND-BROKER.md) checks whether both brokers make the same decisions. The [recorded traces](tests/behaviour/vectors) also check expected answers, so they can catch a mistake shared by both brokers.

The [coverage report](tests/coverage/REPORT.md) lists every requirement and its tests. It keeps apart what is verified for the reference broker and what any implementation can test.

## Ecosystem

[Programs that speak Elastic Message](ECOSYSTEM.md): brokers, adapters, and applications. The protocol depends on none of them.

## Contributing

[Ali Karim](https://github.com/alikarim) maintains the project. See [how changes are reviewed](GOVERNANCE.md).

We’re looking for independent implementations. If you have to guess how a call should behave, please share the smallest exchange that exposes the ambiguity. See [Contributing](CONTRIBUTING.md) for the development setup, the [testing guide](tests/README.md) for all checks, and [Security](SECURITY.md) for private reports.

<details>
<summary>Explore the design, experiments, and roadmap</summary>

- [Overview](specs/00-overview.md) · [Storage schema](crates/broker/src/broker.sql) · [Examples](examples/)
- [Interoperability](specs/06-interop.md) · [Protocol comparisons](specs/protocols/README.md)
- [Evaluation plan](specs/07-evaluation.md) · [Agent trials](probes/NATIVE.md) · [Shared coding assignment](probes/STAGE3.md) · [Comparison with other ways](probes/COMPARISON.md)
- [Failure simulations](probes/HARDENING.md) · [Second broker comparison](probes/SECOND-BROKER.md)
- [Roadmap](specs/08-roadmap.md) · [Open questions](specs/09-open-questions.md)

</details>

## License

The protocol, reference implementations, documentation, tests, and website are licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) for attribution. The [third-party schemas](tests/official/README.md) and [Inter font](website/public/Inter-LICENSE.txt) retain their own licenses.

### CLI compatibility and packaging

Use Rust 1.95 or newer. Run `em --version` for the executable and protocol versions.
`em status --json` includes `schema_version` (currently 1), `protocol` (currently
`em/0.3`), `agents` and `requests`. Add `--all` to include closed requests. Unknown
commands, malformed decision arguments and unsupported status options exit 2.
Runtime failures exit 1. Both `em retry -- ID` and `em close -- ID` also accept the legacy spelling without `--`. In `em run`, `--` separates the host's own arguments.

Use regular files for the brief and its one-shot update. A final symlink is
rejected. Keep the containing directory outside writable project folders.
The stored-message JSON Schema checks object structure. Also run the protocol
validator for the combined 8,000-character text and canonical data limit across
parts. The portable message cases exercise both Rust and JavaScript readers.

Generate the dependency notices for the build host from this checkout with
`python3 scripts/notices.py > ThirdPartyNotices-ElasticMessage.txt` and ship
the file with the binary.
