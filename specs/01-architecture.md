# 01. Architecture

## Layers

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

The protocol is the only thing that all of them share. Client apps and adapters are independent participants: each speaks to the broker directly, and no message passes through the client app on its way to an adapter. An adapter belongs to one kind of host, a client app to the person. **Neither is part of the protocol:** `em run claude` is a command of our client app, and another app may start agents in its own way.

| Layer | Pages |
|---|---|
| Protocol | [Messages and calls](02-protocol.md), [delivery and obligations](03-delivery-and-obligations.md), [guarantees](11-guarantees.md), [versions](15-versioning.md) |
| Broker | [What it does at each call](12-broker.md), [security](04-security.md) |
| Adapters | [One page for each host](adapters/README.md) |
| Client apps | [Commands](05-interfaces.md), [what a person sees](13-view.md) |

## Our programs

How the client app `em` runs two agents:

```
  em run claude                              em run codex
  ├─ claude (its normal interface)           ├─ codex (its normal interface) ─┐
  │   ├─ em hook …   deliver                 ├─ codex app-server ◀────────────┘
  │   └─ em mcp      act                     │   └─ em mcp          act
  │                                          └─ adapter thread ──▶ app-server   deliver
  └──────────────┐                                 ┌───────────────┘
                 ▼                                 ▼
            ┌───────────── em broker ──────────────────┐
            │ who is calling · rules · obligations     │── SQLite
            └──────────────────────────────────────────┘
```

One binary, `em`, plays every part today: client app, adapters and broker. Between them is only the protocol, so they could be separate programs: [how they will be divided](16-packages.md).

| Part | Decides | Holds |
|---|---|---|
| **Broker** | *Whether* and *what*: identity, permission, order, obligations, limits | SQLite, the only lasting state |
| **Adapter** | *How* and *when* for one kind of host | Nothing |
| **Tools** (`em mcp`) | Nothing; they pass the agent's calls on | Nothing |
| **Client app** (`em run`, `status`, `retry`, `close`) | Nothing; it passes the person's decisions on | Nothing |

## Broker

- One per user. `em run` starts it, and every running launcher starts it again if it dies. It leaves after a minute without agents and without an open connection, so a program that shows its state keeps one open. It also leaves when its socket file is deleted or replaced: nobody could reach it, and its lock would keep out the next one.
- Every rule is a plain function that is given the caller and the time ([broker.rs](../crates/em/src/broker.rs)). The socket server around it adds only the caller's identity and a one-second clock.
- States of a session: `starting`, `working`, `idle`, `blocked`, `gone`.
- Unix socket only. macOS only so far, because identity uses its process calls.

## Adapter

It reports the session's state and asks at the right moments: *is there something to put in now?* It does not know what an obligation is. The page of each host lists the moments: [Claude Code](adapters/claude-code.md), [Codex](adapters/codex.md).

**Failure rule:** a hook that cannot reach the broker within half a second ends quietly with success. A broken bus must not break someone's work.

## A request, end to end

1. Claude calls the tool `ask` with `to: codex-1`.
2. The broker identifies the caller as `claude-1` and stores the message, a delivery and an open obligation, in one transaction.
3. Codex is working. Its adapter is told that something is pending, takes the text and steers the running turn with it.
4. Codex finishes its own work and forgets the question. The turn ends, the obligation is open, and the adapter starts a turn with the original question.
5. Codex calls `answer`. The obligation closes.
6. Claude is idle. A waiting hook wakes it, and it reads the answer from its `inbox`.

## Code

| Folder | Holds |
|---|---|
| `crates/core` | The message: fields, checks, hash |
| `crates/em` | Broker (`broker.rs`, `server.rs`, `peer.rs`), adapters (`claude.rs`, `codex.rs`), tools (`mcp.rs`), client app (`main.rs`, `client.rs`) |
| `crates/interop` | The translators and [their test](10-conformance.md). It uses `core` only |
