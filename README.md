# Elastic Message

An open protocol for AI agents to exchange messages, track replies and recover interrupted requests, and a broker that speaks it. It belongs to no editor, model or vendor: [anybody may implement it](specs/14-implementing.md).

The broker lets CLI coding agents talk to each other. Claude Code and Codex work today; Antigravity (`agy`), Kiro and others are planned.

**The idea in one line:** the program that runs the agent puts messages into the agent's context and tracks the replies owed, so the model does not have to remember to check anything.

**Status:** developer preview of a draft, `em/0.2`, 2026-12-21, macOS only. It will still change, and versions before 1.0 do not understand each other. Of 148 requirements, 98.0 % are verified for our broker and 78.4 % can be tested in any implementation: [coverage](tests/coverage/REPORT.md). **What helps most now is somebody outside this project who builds one:** [how](specs/14-implementing.md), and [the test](tests/conform/README.md). Claude Code and Codex exchange questions in their normal interfaces, and an interrupted question is restored: [first measurements](probes/NATIVE.md). They have finished a small shared coding assignment, also after an interruption: [stage 3](probes/STAGE3.md). The broker's rules hold in 1,500 random simulated worlds, and its speed does not depend on the size of its history: [hardening](probes/HARDENING.md). What a person needs to see is [specified](specs/13-view.md) too; Sona, a separate application, is the first to show it. Long sessions and larger assignments are untested.

## Use

```
cargo build --release            # target/release/em
em run claude --name a           # in one terminal
em run codex --name b            # in another, in the same project
```

Then tell one of them, for example: *ask `b` whether the parser accepts empty input*. `em status` shows what is open and what needs you. Everything is passed for that launch only; no configuration is changed.

## Test

```
python3 tests/coverage/coverage.py  # every requirement: its tests pass, and fail without the rule
cargo test                       # broker rules, real processes and kills, 13 protocols
tests/brokers.sh up              # NATS, RabbitMQ and Kafka in Docker
EM_BROKERS=1 cargo run -p em-interop     # all 16 protocols
tests/brokers.sh down
node tests/verify/hashes.mjs     # recompute the hashes without the Rust code
EM_SEEDS=1500 cargo test --release -p em --test simulation         # more random worlds
python3 tests/behaviour/compare.py random target/release/examples/trace "node tests/behaviour/second/broker.mjs"  # against a second broker; build the example `trace` first
cargo run --release -p em --example load -- 1000 1000000           # speed against history
```

`cargo run -p em-interop -- 200 7` uses 200 random messages with seed 7. Results go to `report/`. The live measurements use your own quota: `native.py`, `effects.py`, `situations.py`, `coding.py`, `privacy.py` and `long/run.py` in `probes/`.

## Read in this order

| File | Question it answers |
|---|---|
| [specs/00-overview.md](specs/00-overview.md) | What problem is this, and what is out of scope? |
| [specs/01-architecture.md](specs/01-architecture.md) | What are the parts and who does what? |
| [specs/02-protocol.md](specs/02-protocol.md) | What does a message look like? |
| [specs/03-delivery-and-obligations.md](specs/03-delivery-and-obligations.md) | How does a message arrive, and what stops an agent from forgetting it? |
| [specs/04-security.md](specs/04-security.md) | What may one agent cause another to do? |
| [specs/05-interfaces.md](specs/05-interfaces.md) | What do agents and people type and see? |
| [specs/06-interop.md](specs/06-interop.md) | How do other protocols attach? |
| [specs/07-evaluation.md](specs/07-evaluation.md) | How do we know it works? |
| [specs/08-roadmap.md](specs/08-roadmap.md) | What is built first, and what stops us? |
| [specs/09-open-questions.md](specs/09-open-questions.md) | What is undecided or untested? |
| [specs/10-conformance.md](specs/10-conformance.md) | Does content survive from one protocol to another? |
| [specs/11-guarantees.md](specs/11-guarantees.md) | What is promised, and what is not? |
| [specs/12-broker.md](specs/12-broker.md) | What does a broker do at each call? |
| [specs/13-view.md](specs/13-view.md) | What does a person see? |
| [specs/14-implementing.md](specs/14-implementing.md) | How do I build my own? |
| [specs/15-versioning.md](specs/15-versioning.md) | Which versions understand each other? |
| [tests/conform/](tests/conform/README.md) | Does my implementation keep the rules? |
| [tests/coverage/REPORT.md](tests/coverage/REPORT.md) | Which requirements are verified by a test, and which are not? |
| [specs/protocols/](specs/protocols/README.md) | What do 20 known protocols do, and how do they translate? |
| [specs/adapters/](specs/adapters/README.md) | How is each agent reached? |

Machine-readable: [schemas/message.schema.json](schemas/message.schema.json), [schemas/broker.sql](schemas/broker.sql), [examples/](examples/).

`em` is a working name for the command. To take part: [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md).

## License

[Apache-2.0](LICENSE), for everything here: the protocol, its schemas and pages, both brokers, the tests and the website. You may use, change and sell it, also as part of a closed product, if you keep the notices.

Not ours, under their own licenses: the [schemas of other protocols](tests/official/README.md) and the website's font, [Inter](website/public/Inter-LICENSE.txt) (SIL Open Font License 1.1).

Programs that use Elastic Message, such as Sona, choose their own license.
