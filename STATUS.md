# Implementation status

**Developer preview.** The protocol is `em/0.2`. It can be tried on one computer, and it can still change in ways that older programs do not understand. It is not ready for production.

| Question | Short answer |
|---|---|
| [Is the protocol stable?](#protocol) | Not yet. Both sides have to use the same version |
| [Is there a program to run?](#reference-implementation) | Yes, on macOS, for one computer |
| [How well is that program tested?](#two-coverage-figures) | 145 of 148 requirements are verified |
| [How much can another program test?](#two-coverage-figures) | 116 of 148 requirements |
| [Does it work with software by others?](#work-with-software-by-others) | Partly shown. No independent implementation exists yet |

## Protocol

| Part | State |
|---|---|
| Messages, calls, delivery, obligations, recovery | Specified in `em/0.2` |
| Compatibility between versions | Promised from `em/1.0`. Until then a minor version may [change a meaning](specs/15-versioning.md) |
| Independent review of the specification or the security model | None yet |

## Reference implementation

| Part | State |
|---|---|
| Broker and command-line client | Built for macOS. Local Unix socket, one computer, messages stored in plain text |
| Adapter for Claude Code | Built, checked with 2.1.354 |
| Adapter for Codex | Built, checked with 0.178.0 |
| Second broker, in JavaScript | For comparing answers only. It does not establish who is calling |
| Linux, Windows | Not built |
| Communication between computers | Not built. It needs a design for identity first |
| Release | None. It is built from source |

## Two coverage figures

**145 of 148 requirements are verified. Three remain unverified.** The two figures answer different questions, and neither is a share of tests that pass.

| Figure | Requirements | What it says |
|---|---|---|
| Reference | 145 of 148 | Verified for our broker: the tests pass, and they fail when the rule is deliberately broken |
| Portable | 116 of 148 | A broker or reader by anybody can be tested on these with [`em-conform`](tests/conform/README.md) |

**The three unverified ones:** two say how an agent should behave and need more trials with real agents. One needs a person to review the wording of errors. No test of them has failed; there is not enough evidence yet.

**Identity and authority** has 21 of 24 for the reference and 6 of 24 portable. The low second figure does not mean that the others are untested. Who is calling is established by the operating system, so our tests of it run only with our own programs on macOS.

Another 4 requirements begin to apply with a later version and are not counted. The [coverage report](tests/coverage/REPORT.md) lists every requirement and its tests.

## Work with software by others

The [interoperability suite](specs/10-conformance.md) sends messages between 16 protocols and transports and compares them by hash.

| What is tested | By others | Ours |
|---|---|---|
| A2A, MCP, ACP, CloudEvents | The published schemas | Both ends of each exchange |
| NATS, RabbitMQ, Kafka | The real servers, in Docker | Both ends of each exchange |
| Claude Code, Codex | The real programs, in short trials | The adapters |
| Another broker or client of `em` | None yet | – |

The tested round trips preserved the canonical Elastic Message hash. This does not show that a given MCP server or A2A agent works with Elastic Message. Tests against the official libraries are planned. The broker itself listens only on its Unix socket.

## Under discussion

These are not part of `em/0.2`.

| Topic | State |
|---|---|
| How long a message is good for: separate limits for delivery, start and outcome | [Draft proposal](https://github.com/alikarim/elasticmessage/pull/2) |

## Known limits

- **An action outside the broker can happen twice.** Elastic Message makes an unknown outcome visible. It cannot undo it or prevent it. See [what is not promised](specs/11-guarantees.md).
- The broker sees messages, not work. It cannot tell whether an answer is right, or whether an agent did what it says.
- Programs of the same user on the same computer are trusted to some degree. See [what security does not stop](specs/04-security.md#what-this-does-not-stop).
- Long runs with real agents, compacted conversations and larger teams have not been measured enough.
- A sudden loss of power has not been tested. A broker that is killed while writing has.

Something here is wrong or missing? Please [open an issue](https://github.com/alikarim/elasticmessage/issues).
