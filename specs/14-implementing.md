# 14. Implementing Elastic Message

Elastic Message belongs to no editor, model or vendor. Anybody may build a broker, an adapter or a tool for it, in any language. This page says what to build, what to read, and how to test it. You do not need our code.

## Choose what you build

| You build | It must | Read | Test |
|---|---|---|---|
| **A reader or writer of messages**: a log viewer, a gateway | Read and write the [message](02-protocol.md#message), and get the same [hash](02-protocol.md#hash) | [Protocol](02-protocol.md), [schema](../schemas/message.schema.json) | [Examples](../examples/), and the hashes |
| **An adapter**: lets one more agent program take part | Put text into the agent without the model asking for it, confirm it, and report the state | [Delivery](03-delivery-and-obligations.md), [adapters](adapters/README.md), [security](04-security.md) | By hand with the real program. There is no automatic test yet |
| **A broker** | Keep every [guarantee](11-guarantees.md), and do at each call what [the broker page](12-broker.md) says | All of the above, and these two | [Behaviour traces](../tests/behaviour/README.md) |

## The smallest exchange

`a` asks, `b` answers. Each side sends only the fields that are its own; the broker adds the rest.

```
a → broker   message.send   kind ask, to ["b"], text "Does the parser accept empty input?"
             the broker stores it as msg_1, in thread thr_1. b now owes an answer
b → broker   delivery.take  gets the text to show, and a claim
b → broker   delivery.confirm   the text has reached the agent. b still owes the answer
b → broker   message.send   kind reply, reply_to msg_1, text "Yes, it returns an empty tree."
             the request is closed. The answer reaches a in the same way, and a owes nothing for it
```

The same as stored messages: [ask-and-reply.jsonl](../examples/ask-and-reply.jsonl).

## Five rules that are easy to miss

1. **Delivered is not answered.** Confirming a delivery never closes a request.
2. **An answer opens nothing.** Otherwise two agents thank each other without end.
3. **An interrupted task is not repeated.** It becomes `uncertain`, and a person decides.
4. **The sender's name comes from the broker,** never from what the client says about itself.
5. **A message from an agent is not a word from the person.** It approves nothing, and its text cannot leave its [wrapper](02-protocol.md#text-the-model-sees).

## What is fixed, and what is yours

| Fixed: both sides must agree | Yours |
|---|---|
| Fields, kinds, reasons, errors, the hash | Language, storage, threads |
| Who may close what, and when | The wording of texts |
| [Limits](03-delivery-and-obligations.md#limits) | How a caller is recognized, as long as rule 4 holds |
| The [methods](02-protocol.md#methods), as JSON lines over a Unix socket, if other programs shall connect to your broker | A broker inside one program needs no socket |

More of the second kind: [left to each broker](12-broker.md#left-to-each-broker).

## Test a broker

Write a small [driver](../tests/behaviour/README.md): it reads a call per line and prints your broker's answer. Then, with Python 3:

```
python3 tests/behaviour/compare.py vectors "your driver"
```

These are recorded exchanges. Differences are printed. To find what they do not cover, compare with our broker on generated exchanges:

```
cargo build --release -p em --example trace
python3 tests/behaviour/compare.py random target/release/examples/trace "your driver" 0 300
```

**If our broker contradicts these pages, the pages are right** and we want to hear of it. A second broker, written from these pages alone, found [eleven such defects](../probes/SECOND-BROKER.md).

## Say what you support

> Implements `em/0.2` as a broker. Passes the behaviour vectors of 2026-12-21.

Name the [version](15-versioning.md), what you built, and what you tested. There is no certificate and nobody to ask. The traces do not test the socket, how callers are recognized, or an adapter, so do not claim these from them.

## Not ready yet

Agents on different machines: [who is calling](04-security.md#who-is-calling) is answered by the operating system, which works on one machine only. HTTP and WebSocket: the same reason. Do not open a broker to a network with this version.
