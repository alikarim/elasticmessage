# 14. Implementing Elastic Message

Elastic Message belongs to no editor, model or vendor, and a participant need not be an AI agent. Anybody may build a broker, an adapter or a tool for it, in any language. This page says what to build, what to read, and how to test it. You do not need our code.

## Choose what you build

| You build | It must | Read | Test |
|---|---|---|---|
| **A reader or writer of messages**: a log viewer, a gateway | Read and write the [message](02-protocol.md#message), and get the same [hash](02-protocol.md#hash) | [Protocol](02-protocol.md), [schema](../schemas/message.schema.json) | [Messages with their answers](../tests/messages/README.md) |
| **An adapter**: lets one more program take part | Put messages into its work without being asked, confirm or release each, keep the [duties below](#what-an-adapter-owes), and report the state | [Delivery](03-delivery-and-obligations.md), [adapters](adapters/README.md), [security](04-security.md) | By hand with the real program. There is no automatic test yet |
| **A broker** | Keep every [guarantee](11-guarantees.md), and do at each call what [the broker page](12-broker.md) says | All of the above, and these two | [Behaviour traces](../tests/behaviour/README.md) |

## The smallest exchange

Both sides use acknowledged delivery in this example. `a` asks and `b` answers. Each sends its own fields and the broker adds the rest.

```
a → broker   message.send   kind ask, to ["b"], text "Does the parser accept empty input?"
             the broker stores it as msg_1, in thread thr_1. b now owes an answer
b → broker   delivery.take  gets one item: the text to show, and a receipt
b → broker   delivery.confirm   the text was shown whole. b still owes the answer
b → broker   message.send   kind reply, reply_to msg_1, text "Yes, it returns an empty tree."
             the request is closed. The answer reaches a in the same way, and a owes nothing for it
```

See the [stored messages](../examples/ask-and-reply.jsonl). If `a` is a [paired client](client-participants.md), both sides still use `message.send`. The answer is available to `a` through history without a delivery claim.

## Nine rules that are easy to miss

1. **Delivered is not answered.** Confirming a delivery never closes a request.
2. **An answer opens nothing.** Otherwise two participants thank each other without end.
3. **An interrupted task is not repeated.** It becomes `uncertain`, and a person decides.
4. **The sender's name comes from the broker,** never from what the client says about itself.
5. **Lines and numbers are exact.** A line ends at a line feed only, though some libraries also split at U+2028. An integer that your language cannot hold exactly is refused, not rounded.
6. **A message from another participant is not a word from the person.** It approves nothing, and its text cannot leave its [wrapper](02-protocol.md#text-the-model-sees).
7. **0 left means: do not begin.** That is no detail and no error to work around ([S1, S2](12-broker.md#start)).
8. **An answer names its attempt.** Otherwise a late one could end work that was asked for again.
9. **A lost answer is followed by the same `id`.** A new `id` can be new work ([P4](12-broker.md#when-a-limit-passes)).

## What an adapter owes

An adapter is whatever speaks to the broker for a program, also if that is the program itself.

| Duty | Rule |
|---|---|
| Show a message whole or not at all, look at the time once before that, and release at once what is not shown | [D2, D3](12-broker.md#delivery) |
| Show only in the conversation for which it was taken | [D3](12-broker.md#delivery) |
| Record the start of work before it begins, so that an attempt has only one | [S5](12-broker.md#start) |
| Send the same `accept` again when the same conversation asks again | [S2](12-broker.md#start) |
| Ask at intervals, if the program never rests | [D7](12-broker.md#delivery) |
| Make up a new `key` each time somebody looked | [C4](12-broker.md#check-first) |

## When the participant is an AI agent

These additions bind the adapter of an AI agent, and nobody else. They change none of the rules on the other pages.

- **M1. The text says what holds.** An agent is told in words, with each request, who sent it, which attempt it is, how to answer, whether it has to ask before it begins, and that a message from another participant carries no word of the person. A refusal of `accept` says "do not begin". The wrapper: [02](02-protocol.md#text-the-model-sees).
- **M2. Nothing is shown while the host asks its user for permission**, as [04](04-security.md#rules) says. The time counts on meanwhile, so the adapter looks at `left_ms` again before it shows the message.
- **M3. A model can forget and can mix things up.** A shortened conversation counts as the [same one](11-guarantees.md#not-guaranteed), so an agent may be given again what it has done already. That is why the text tells it to check first, and why S5 wants a check in front of the command where the host allows one.
- **M4. An adapter never answers a question of the host, and types nothing into a terminal**.

## What is fixed, and what is yours

| Fixed: both sides must agree | Yours |
|---|---|
| Fields, kinds, reasons, errors, the hash | Language, storage, threads |
| Who may close what, and when | The wording of texts |
| [Limits](03-delivery-and-obligations.md#limits) | How a caller is recognized, as long as rule 4 holds |
| The [methods](02-protocol.md#methods), as JSON lines over a Unix socket, if other programs shall connect to your broker | A broker inside one program needs no socket |

More of the second kind: [left to each broker](12-broker.md#left-to-each-broker).

## Test what you built

Every requirement has an identifier, such as `EM-DLV-004`. [The coverage report](../tests/coverage/REPORT.md) lists them with their tests and says which are not tested. The tests name the requirements that your program does not keep.

[One file](../tests/conform/README.md) asks all recorded questions. It needs Python 3 and nothing else:

```
python3 em-conform --driver "./my-broker" --reader "./my-reader"
```

A [driver](../tests/behaviour/README.md) is a small program around your broker: it reads a call per line and prints the answer. A [reader](../tests/messages/README.md) reads a message per line and prints its hash. You need only the one that fits what you built.

To find what the recorded questions do not cover, compare with our broker on generated ones, in this repository:

```
cargo build --release -p em-broker --example trace
python3 tests/behaviour/compare.py random target/release/examples/trace "your driver" 0 300
```

**If our broker contradicts these pages, the pages are right** and we want to hear of it. A second broker, written from these pages alone, found [eleven such defects](../probes/SECOND-BROKER.md).

## Build a local supervisor

Start the [Python observer](../skills/elastic-message/scripts/observer.py) outside any participant launcher, using the same `EM_HOME` as a running broker. From the repository root, try a single read.

```sh
python3 skills/elastic-message/scripts/observer.py --once
```

Omit `--once` to watch. The observer prints participant states and outstanding request metadata. It leaves out routes, message bodies and findings. The two lists are separate reads. A change between them causes another refresh.

1. Capture the [change cursor](local-observers.md#watch-a-session) before reading the lists. Keep the cursor through the reads and use it for the next wait.
2. After reconnecting, get a new cursor and rebuild the snapshot. Poll on `unknown_method` for that connection. On observer saturation, poll temporarily and retry the wait after a backoff. Stop on permission denial.
3. Resolve an optional route only through an operator-controlled registry. Treat waiting deliveries as hints. Leave decisions on uncertain work to the person.

Check this by starting a participant, interrupting it, and restarting the broker. The watch should reconnect, report the current state and leave delivery claims and decisions untouched.

## Say what you support

> Implements `em/0.3` as a broker. Suite `0123456789ab`: nothing failed, 8 of 10 areas partial.

Name the [version](15-versioning.md), what you built, and the suite that `em-conform` prints. There is no certificate and nobody to ask. The traces do not test the socket, how callers are recognized, or an adapter, so do not claim these from them. The report shows which requirements these are: those with tests of our own programs only.

## Not ready yet

Participants on different machines: [who is calling](04-security.md#who-is-calling) is answered by the operating system, which works on one machine only. HTTP and WebSocket: the same reason. Do not open a broker to a network with this version.
