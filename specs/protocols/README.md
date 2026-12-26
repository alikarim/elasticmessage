# Protocol survey

Twenty-two protocols, what each does well, and what `em` takes from it. The mapping to `em` is in [translation.md](translation.md).

**Checked** = the current specification or project page was read on 2026-12-21. **Known** = long-established and described from general knowledge; confirm against the standard before building a gateway.

## They are not the same kind of thing

| Layer | Question it answers | Examples |
|---|---|---|
| Meaning | What is being asked, and is it finished? | A2A, MCP Tasks, `em` |
| Session | How do I drive one agent or interface? | ACP, AG-UI |
| Events | How do I learn that something happened? | MCP Events, CloudEvents, webhooks |
| Brokers | How does it get to many receivers reliably? | MQTT, NATS, AMQP, Kafka |
| Transport | How do bytes move? | HTTP, SSE, WebSocket, gRPC, SSH, FTP |

`em` is a **meaning** protocol. It can run on any transport, so HTTP or WebSocket are *bindings* of `em`, not translations.

## Agent protocols

| # | Protocol | Purpose | Streaming | Can start work in an idle agent | Status | `em` takes |
|---|---|---|---|---|---|---|
| 1 | **MCP** 2026-07-28 | Agent to tools and data | Response stream; `subscriptions/listen` | **Yes, with the Events extension**, if the client supports it | Checked | Capability discovery, cursors, `truncated` |
| 2 | **A2A** 1.0 | Agent service to agent service | Yes, status and artifact updates | The remote service decides | Checked | Content parts, task states |
| 3 | **ACP** (Agent Client Protocol) | Client to coding agent | Yes, `session/update` | Yes, `session/prompt` | Checked | Resource links; the client owns permission prompts |
| 4 | **ACP** (Agent Communication Protocol, IBM) | Agent to agent over REST | Yes | The service decides | Checked: merged into A2A | Nothing separate; use A2A |
| 5 | **AG-UI** | Agent to user interface | Yes, start / content / end events | No, it is for display | Checked | Shape of streamed text |
| 6 | **ANP** | Agents across the open internet, with decentralized identity | Not checked | Not checked | Checked: overview only | Nothing in version 1 |
| 7 | **SLIM** (AGNTCY) | Secure messaging layer beneath A2A and MCP | Not checked | No, it is a transport | Checked: overview only | Nothing in version 1 |

Two different protocols share the name ACP. In these documents ACP means the Agent **Client** Protocol.

## Web transports

| # | Protocol | Direction | Streaming | After a disconnect | Status | Role for `em` |
|---|---|---|---|---|---|---|
| 8 | **HTTP / REST** | Request and response | Chunked body | Retry | Known | Binding |
| 9 | **SSE** | Server to client | Yes, text | `Last-Event-ID` | Known | Binding, paired with HTTP |
| 10 | **WebSocket** | Both | Yes | Nothing built in | Known | Binding |
| 11 | **gRPC** | Both | Yes, typed | Nothing built in | Known | Later |
| 12 | **Webhooks** | Server to a URL | No | Sender retries | Known | Gateway |
| 13 | **JSON-RPC 2.0** | Call format, any transport | No | Not covered | Known | **Used** for all methods |

## Brokers and event formats

| # | Protocol | Pattern | Delivery | Replay | Status | `em` takes |
|---|---|---|---|---|---|---|
| 14 | **MQTT** | Topics | At most, at least or exactly once | Last retained message | Known | At-least-once with acknowledgement; "last will" becomes `gone` |
| 15 | **NATS** | Subjects, request and reply | At most once; at least once with JetStream | With JetStream | Known | Candidate for multi-machine use |
| 16 | **AMQP** (RabbitMQ) | Queues and exchanges | At least once | No, consumed when acknowledged | Known | Claim, confirm, and a place for failed messages |
| 17 | **Kafka** | Ordered log | At least once; exactly once within Kafka | Yes, by offset | Known | One ordered log with positions |
| 18 | **CloudEvents** | Event envelope only | Not covered | Not covered | Checked | `source` + `id` identifies an event |

## Remote access and files

| # | Protocol | Pattern | Delivery | After a disconnect | Status | Role for `em` |
|---|---|---|---|---|---|---|
| 21 | **SSH** | An encrypted connection that starts a program on another computer | As its connection: in order, while it stands | Nothing built in | Known | Binding, like stdio. Also proves who both ends are |
| 22 | **FTP**, SFTP | Files put into and taken from a folder | None of its own: the receiver looks for new files | The transfer can be repeated | Known | Binding for systems that only exchange files. FTP itself is not encrypted |

## People's chat

| # | Protocol | Pattern | Status | Role for `em` |
|---|---|---|---|---|
| 19 | **Matrix** | Federated rooms, synchronized history | Known | Gateway, so a person can follow from a phone |
| 20 | **XMPP** | Presence, direct chat, rooms | Known | Same; presence resembles our session states |

Vendor interfaces such as the Codex app-server are not general protocols. They are covered in [adapters](../adapters/README.md).

## Payments

**x402** (version 2, checked) lets a client pay for a resource in the middle of a request. It is not a messaging protocol, so it is not counted above. It can ride on HTTP, MCP or A2A. For `em` it matters only at a gateway to paid remote agents: see [payments](translation.md#payments-x402).

## What the survey shows

1. **No protocol here tracks "you owe me an answer" across a turn end.** A2A and MCP Tasks record that a task is unfinished, but neither stops an agent from ending its turn and forgetting it. That is what `em` adds.
2. **Everyone agrees on content parts.** A2A, MCP and ACP all carry typed parts, not one string.
3. **Failed is not the same as refused.** A2A separates them, and `em/0.1` did not.
4. **Streaming needs a separate path.** Fragments are for people watching. An agent should be given the finished text.
5. **MCP Events may become the standard way to wake an agent.** See below.

## MCP Events: watch closely

The official extension `io.modelcontextprotocol/events` lets a client subscribe and "have an agent react when they occur, even when no user is present". It delivers by poll, push or webhook, and resumes from a cursor. It is Final as a proposal and in Beta as an extension.

The public support matrix on 2026-12-21 lists ChatGPT, OpenClaw, Docker Agent and fast-agent. **Claude Code and Kiro are listed without it; Codex, `agy` and Gemini CLI did not appear in our search of the page.**

So: the broker SHOULD offer an Events server early, since one adapter would then reach every client that adopts it. Host-specific adapters remain necessary until then. If the main CLIs adopt Events, delivery becomes a solved problem and the lasting value of `em` is obligations, limits and the shared view.

## Sources

[MCP](https://modelcontextprotocol.io/specification/2026-07-28) ·
[MCP Events](https://modelcontextprotocol.io/extensions/events/overview) ·
[MCP Tasks](https://modelcontextprotocol.io/extensions/tasks/overview) ·
[MCP support matrix](https://modelcontextprotocol.io/extensions/client-matrix) ·
[A2A definition](https://github.com/a2aproject/A2A/blob/main/specification/a2a.proto) ·
[Agent Client Protocol](https://agentclientprotocol.com) ·
[IBM ACP](https://github.com/i-am-bee/acp) ·
[AG-UI events](https://docs.ag-ui.com/concepts/events) ·
[ANP](https://github.com/agent-network-protocol/AgentNetworkProtocol) ·
[SLIM](https://github.com/agntcy/slim) ·
[CloudEvents](https://github.com/cloudevents/spec/blob/main/cloudevents/spec.md)
