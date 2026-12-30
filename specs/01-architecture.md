# 01. Architecture

```
     Client applications                  Adapters
   CLI · IDE · dashboard          agents · services · tools
             │                               │
             │ start, show, retry, close     │ deliver, confirm, report
             ▼                               ▼
 ═════════════════ Elastic Message protocol ═════════════════
                            │
                            ▼
                          Broker
                            │
                            ▼
                         Storage
```

**The protocol is the only thing that all of them share.** It names no product, vendor, editor, model or programming language. Each part can be replaced alone.

Client applications and adapters talk directly to the broker. A **participant** is a named agent or program that exchanges messages. Its launcher binds the name to a process. An **operator** outside participant launchers can inspect the broker. Starting a session, retrying or closing a request also requires a terminal.

An **observer** is an operator client that reads state. A **supervisor** can combine those observations with its own notification policy. These are client roles. The broker retains authority over requests. [Local observers](local-observers.md) describes the optional change cursor and launch routes.

| Part | Decides | Holds |
|---|---|---|
| **Broker** | *Whether* and *what*: identity, permission, order, obligations, limits | The only lasting state |
| **Adapter** | *How* and *when*, for one kind of program | Nothing |
| **Client application** | What to show and when to notify the person | Local settings and refresh cursors |

| Part | Pages |
|---|---|
| Protocol | [Messages and calls](02-protocol.md), [delivery and obligations](03-delivery-and-obligations.md), [guarantees](11-guarantees.md), [versions](15-versioning.md) |
| Broker | [What it does at each call](12-broker.md), [security](04-security.md) |
| Adapter | [What it does](adapters/README.md#what-an-adapter-does), [how it is tested](14-implementing.md) |
| Client application | [What a person sees](13-view.md) |

## Broker

One for each user. It is the only one that knows what an obligation is, and it does not know how a particular program works. How it stores things is its own choice.

## Adapter

It connects one kind of program. It reports whether that program is working, idle or blocked, and asks at the right moments: *is there something to put in now?* An adapter that cannot reach the broker stays silent: a broken bus must not break someone's work.

## A request, end to end

1. `a` sends an `ask` to `b`.
2. The broker recognizes the caller as `a` and stores the message, a delivery and an open obligation, all together.
3. `b` is working. Its adapter is told that something is pending, takes the text and puts it into the running work.
4. `b` finishes its own work and forgets the question. The obligation is open, so its adapter gives it the question again.
5. `b` answers. The obligation closes.
6. `a` is idle. Its adapter wakes it, and it reads the answer.

## Existing programs

How our own are built: [the reference implementation](../crates/README.md). What works with the protocol today: [ecosystem](../ECOSYSTEM.md).
