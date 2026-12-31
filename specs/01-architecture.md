# 01. Architecture

A **client** connects to a server. A **participant** is a named identity
that sends or receives messages. The **user** controls who may act.
The rules call the operator who authorizes work and resolves an
interruption **the person**. A message conveys no operator authority.

```
           Clients, including adapters
                       │
           Elastic Message protocol
                       │
             Server with a broker
                       │
                    Storage
```

| Layer | Responsibility |
|---|---|
| Protocol | Message format, sender and recipient, delivery, obligations, limits and recovery. It specifies what other participants can observe. |
| Server | Authenticate clients, authorize each operation, enforce the rules and persist the results. The server chooses how to manage accounts, permissions and storage. |
| Client | Connect, present messages and decide how to use them. An adapter connects a program to its host's inbox or running conversation. |

**The protocol is the only thing that all of them share.** It names no product, vendor, editor, model or programming language. Each part can be replaced alone.

A client may observe without a name or represent authorized participants.
Each send has one authenticated sender. The broker checks the sender's
authority in the relevant scope. The message body cannot choose an identity.
Both [receipt modes](03-delivery-and-obligations.md#receipt-modes) use
`message.send`. Only participants using acknowledged delivery can take on an obligation.

## The reference local server

The local server uses the operating system account and a private socket.
It needs no account database. It attributes a session to a launcher and
can also [pair a client process](client-participants.md) with one name in
one project. These are local authorization mechanisms. Other servers can
establish authority differently while enforcing the same message rules.

An [observer](local-observers.md) reads state. A supervisor can combine
observations with notification policy. Both are client roles.

| Part | Pages |
|---|---|
| Protocol | [Messages and calls](02-protocol.md), [delivery and obligations](03-delivery-and-obligations.md), [guarantees](11-guarantees.md), [versions](15-versioning.md) |
| Broker | [What it does at each call](12-broker.md), [security](04-security.md) |
| Adapter | [What it does](adapters/README.md#what-an-adapter-does), [how it is tested](14-implementing.md) |
| Client application | [What a person sees](13-view.md) |

## Broker

The broker is the part of the server that decides who owes what. It applies permission checks, commits messages and obligations together, and enforces recovery rules. The reference server runs one broker per local home.

## Adapter

It connects one kind of program. It reports whether that program is working, idle or blocked, and asks at the right moments: *is there something to put in now?* An adapter that cannot reach the broker stays silent: a broken bus must not break someone's work.

## A request, end to end

Both participants in this example confirm delivery.

1. `a` sends an `ask` to `b`.
2. The broker recognizes the caller as `a` and stores the message, a delivery and an open obligation, all together.
3. `b` is working. Its adapter is told that something is pending, takes the text and puts it into the running work.
4. `b` finishes its own work and forgets the question. The obligation is open, so its adapter gives it the question again.
5. `b` answers. The obligation closes.
6. `a` is idle. Its adapter wakes it, and it reads the answer.

## Existing programs

How our own are built: [the reference implementation](../crates/README.md). What works with the protocol today: [ecosystem](../ECOSYSTEM.md).
