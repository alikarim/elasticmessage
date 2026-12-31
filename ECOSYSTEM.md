# Ecosystem

What speaks Elastic Message today. Nothing on this page is part of the protocol, and the protocol depends on nothing here.

## Brokers

| Broker | State |
|---|---|
| [Reference broker](crates/README.md), Rust | Developer preview, macOS and Linux |
| [Second broker](tests/behaviour/second/broker.mjs), JavaScript | For tests only. Written from the specification alone |

## Adapters

| Program | State | Page |
|---|---|---|
| Claude Code | Works | [How](specs/adapters/claude-code.md) |
| Codex | Works | [How](specs/adapters/codex.md) |
| Antigravity | Works | [How](specs/adapters/agy.md) |
| Pi | Works | [How](specs/adapters/pi.md) |
| Local models and OpenAI-compatible servers | The `model` and `server` modes require the desktop companion | [How](specs/adapters/README.md) |
| Any program that uses MCP servers | Works, with limits: it looks for its messages itself and takes no tasks | [How](specs/adapters/mcp.md) |
| Kiro, Gemini, OpenCode | Studied, not built | [Table](specs/adapters/README.md) |

## Client applications

| Application | What it is | State |
|---|---|---|
| [`em`](specs/05-interfaces.md) | Command line: starts agents, shows what is open | Developer preview, in this repository |
| [Sona IDE](https://github.com/alikarim/sona-ide) | A desktop IDE for several agents | Public source, macOS preview |

## Other protocols

Message content is [tested](specs/10-conformance.md) through 18 protocols and transports, among them A2A, MCP, MQTT and Kafka. That is tested translation code. No broker offers it yet.

## Add yours

Open a pull request with one line. Say what works and what you tested; for a broker or a reader, name the suite and the result of [`em-conform`](tests/conform/README.md).
