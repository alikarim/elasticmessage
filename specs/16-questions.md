# 16. Common questions

Short answers, with links to the pages that hold the rules. This page sets no rules of its own.

## Is it for me?

### What problem does it solve?

A message can arrive and the request can still be lost, because the receiver stops, restarts or turns to something else. Elastic Message records who owes an answer. The request stays open until it is answered, refused, withdrawn, out of time or decided by a person.

### When does it help?

- The receiver may be interrupted between taking a request and answering it.
- An answer can take minutes or hours, and somebody has to know that it is still owed.
- Repeating the work could do harm, so an interrupted task should wait for a decision.
- A person wants to see what is open and decide what is stuck.

### When is it too much?

- A call that is answered at once, where the caller can simply try again.
- A notice that nobody has to answer.
- A program that runs once, from start to end.
- Live chat between people, or a stream of many small events.

### Is it only for AI agents?

No. The rules do not depend on what kind of program takes part. AI coding agents are the first use. The [Python participant](../skills/elastic-message/scripts/participant.py) also demonstrates answering questions and handling tasks without a model. The shop and the warehouse in the README are made up.

### Can I connect my own service today?

If it uses MCP servers, [yes, with limits](adapters/mcp.md): it has to look for its messages itself, and it takes no tasks. Otherwise not easily. The protocol is [documented](02-protocol.md#methods) and can be spoken from any language over a local Unix socket. Today's broker accepts only participants that a person [has started](04-security.md#who-is-calling), and there is no other ready adapter for services. That is a limit of this broker, not of the protocol, which leaves open how a participant is recognized. Today it is best suited to trying the protocol, or to [building your own part](14-implementing.md).

### Is it ready for production?

No. It is a developer preview. It runs on one computer, for one person, and any `em/0.x` version may [change the rules](15-versioning.md).

## What can it do?

### Is there an inbox?

Yes. Each agent has one: it shows new messages and every request that the agent still owes an answer. Opening it is not just looking: new messages are [handed over](12-broker.md) to the agent. A request stays in it until it is closed, however often it was read.

The agent does not have to keep looking. Messages are put into its work when it can take them, and an idle agent is woken where its program allows that. Only a program that is [connected through MCP alone](adapters/mcp.md) has to look itself.

### Can an agent receive a message, study it and act on it?

Yes, that is the main use. A question may be answered without changing anything. For work that changes something, the sender uses a task, and the receiver takes tasks only from senders that the person allowed when starting it. What the agent may do on your computer is still decided by its own permissions, not by the message.

### Does the sender have to know how the receiver is connected?

No, and it should not have to. The sender names the receiver and writes one kind of message. The [adapter](01-architecture.md) of the receiver knows how to reach that program, and the answer comes back in the same way. The receiver can change how it is connected, and the sender does not notice.

If a message contains something that the receiver's side cannot take, it is refused and the sender is told. It is not changed silently.

### Can I tell an agent what its goal is?

Yes, but not with a message: no participant may set what you want. Write it into a file and start the agent with [`--brief FILE`](05-interfaces.md#what-an-agent-is-there-for). It is told at the start, and again when you change it. The four coding hosts and the optional `model` and `server` adapters support briefs. The generic MCP launcher does not. Briefs and one-shot `FILE.now` updates default to 3,000 characters each. Set `EM_EXTENDED_BRIEF=1` at launch to raise both limits to 12,000 characters. Keep both files where agents cannot write them.

### Can I watch agents without waking them?

Yes. The [local observer](local-observers.md) waits for a change, then reads the latest state. It does not take a delivery or spend a model turn. An operator outside participant launchers can run [the Python example](../skills/elastic-message/scripts/observer.py). Older brokers can be polled.

### What if a participant is offline?

A launcher can register an optional [Reach identifier](local-observers.md#reach). A supervisor can use it to find the right local contact when the broker reports waiting deliveries. A notice may be waiting even when there is no new task. The broker makes no callbacks. For interrupted work, inspect what happened before deciding whether to retry or close.

### Can I send to several receivers, or to everyone?

A **notice** can name several receivers. Each gets its own copy and confirms it by itself. The protocol has no address for "everyone" yet.

A **question or a task** has exactly one receiver, so that it is always clear who owes the answer. To ask three, send three requests. Groups, roles and topics to subscribe to do not exist.

### Can I send a message at a set time, or every day?

No. A message is offered as soon as the receiver can take it. A sender can only ask that it waits until the receiver has finished its turn, or say how long the message [is good for](#can-i-say-until-when-a-message-is-good).

A timer such as `cron` cannot simply send one either, because today's broker accepts only participants that a person [has started](04-security.md#who-is-calling). Letting other programs take part is still to be designed.

### Can I say until when a message is good?

Yes, with three limits, each in seconds. All are optional:

| Limit | Question | If it passes |
|---|---|---|
| Delivery | Until when may it be handed over? | It is not delivered any more, and you are told |
| Start | Until when may the work begin? | The receiver gets no permission to begin |
| Outcome | From when should a person look at it? | A question ends. A task that may have begun goes to the person |

No limit stops work that is running. See [Limits that the sender sets](03-delivery-and-obligations.md#limits-that-the-sender-sets).

## What happens when something goes wrong?

### Does interrupted work continue where it stopped?

The broker does not store half-finished work. It remembers the **request**, and what happens next depends on its kind:

| Interrupted | What the broker does |
|---|---|
| A question, and the same conversation returns | Gives the question back, marked as interrupted |
| A question, and a different conversation returns | Marks it `uncertain`. A person decides |
| A task that may have begun | Marks it `uncertain`, and asks the receiver to look whether it was done. If it was, the receiver says so and the task is closed. Otherwise a person decides |

Whether the receiver can continue from where it was depends on the receiver. See [Interruption](11-guarantees.md#interruption).

### Is every message delivered exactly once?

No. Delivery is **at least once**: without a confirmation, a message is handed over again and marked as a repeat. Sending the same message twice, with the same `id`, stores it once.

### Is work done exactly once?

Elastic Message cannot promise that. A payment or a deletion may have happened just before the crash that hid it. What it promises is narrower: a task that may have begun is not given to another session unless a person says so. See [what is not guaranteed](11-guarantees.md#not-guaranteed).

### What if nobody answers?

An agent that is about to rest gets up to two reminders. Then the request goes to the person. A question ends after 30 minutes, unless the sender chose another time. A task has no limit unless the sender sets one, and waits for the person.

### What if the broker stops?

Messages and open requests are on disk. A message is stored before its sender is told so. This was tested by killing the broker while it was writing. A crash of the whole system was [not tested](11-guarantees.md#not-guaranteed).

## How does it compare?

These are different tools, and some can work together. The comparison is about what each does **by itself**; much of it can be built on top.

| Tool | What it does well | What Elastic Message adds |
|---|---|---|
| **HTTP or gRPC call** | A direct call with an answer | The request outlives a lost connection or a restart |
| **Message queue**, such as RabbitMQ | Many messages and receivers. Work that was not confirmed is given out again | Confirming a message does not close the request. An interrupted task waits for a decision instead of being repeated |
| **Event log**, such as Kafka | Large, ordered streams that can be read again | A record of who still owes an answer |
| **Workflow engine** | Runs the steps of a process and continues after a crash | Less, not more: it runs no steps. It is for participants that decide by themselves how they work |
| **A2A, MCP** | Agents and tools of different makers understand each other | Reminders before a receiver rests, and rules for what an interrupted request may do next |

If you already have a queue and a table of open requests, you may have most of this. What you would gain is a written set of rules, with tests that check them. More: [protocol survey](protocols/README.md).

### How does it relate to SSH and FTP?

They do other jobs. **SSH** opens a protected connection to another computer. **FTP** and its safer relatives, such as SFTP, move files. None of them records that somebody owes an answer.

| You want to | Use |
|---|---|
| Work on another computer | SSH |
| Move a file | SFTP, or a shared folder |
| Ask for something to be done with that file, and know whether it was | Elastic Message. The message names the file; the receiver opens it with its own permissions |

They can also **carry** Elastic Message: both are among the [18 tested formats and transports](10-conformance.md), and messages came out unchanged. That was tested on one computer. Connecting brokers or participants on different computers is not built yet.

### Does it replace A2A or MCP?

No. Messages can be [translated](protocols/translation.md) to and from both. That translation is tested code in this repository, not a bridge that you can install.

### What do the 306 pairs show?

That a message goes from each of 18 formats and transports to each other one and comes out unchanged. This project's own code sends and receives in every pair. Separate tests use the official A2A and MCP Python SDKs with local echo handlers. They do not exercise a hosted agent. See [Interoperability tests](10-conformance.md).

## What was measured?

### Does it work with real agents?

In small trials, yes. Claude Code and Codex answered a question after being killed and resumed in [9 of 9 trials](../probes/NATIVE.md). Samples of this size find large problems only.

### Does it give better results than working without it?

**Sometimes, and it costs more.** We ran [100 trials](../probes/COMPARISON.md) with `em/0.2`, 25 for each way and 80 of them planned with an interruption, in which Claude Code asked and Codex worked: with Elastic Message, with a shared folder, with a shared folder and a more careful instruction, and with a direct call.

| | Elastic Message | Folder | Careful folder | Direct call |
|---|---|---|---|---|
| Interrupted, and it forgot everything: work done twice | 0 of 10 | 8 of 10 | 0 of 10 | 9 of 10 |
| The same case: finished without the person | 0 of 10 | 8 of 10 | 10 of 10 | 10 of 10 |
| Interrupted, and nobody told it to continue: answered without the person | 10 of 10 | 0 of 10 | 0 of 10 | 10 of 10 |
| Nothing goes wrong: input tokens, mean | 474,000 | 256,000 | 282,000 | 146,000 |

Only Elastic Message neither repeated work nor forgot a request. But if you know in advance what to look for, a shared folder with a good instruction avoids repeated work too, and does not have to ask you. If nothing is ever interrupted, the simpler ways do as well and cost less. The jobs were small, and we chose the cases ourselves.

In [one small coding assignment](../probes/STAGE3.md#2-a-real-assignment) the results were equally correct with and without it, at about 2.7 times the input tokens.

## Privacy and security

### Where are my messages?

In a local SQLite database under `~/.em`, readable by your user account only and **not encrypted**. The broker sends them nowhere, and there is no telemetry. An AI agent that receives a message sends it to its own model provider, like everything else it reads.

### How do I delete them?

Nothing is deleted automatically yet. To delete everything, end all agents, then remove the folder `~/.em`. This also removes open requests. See the [open question](09-open-questions.md#d10-how-long-messages-are-kept).

### Can one agent take over another?

An agent cannot send in another's name, and it cannot approve anything for the person. A task needs permission that the person gave at launch. But a message is text that a model reads, and it can still persuade. The broker is also no protection against a hostile program running under your user account. See [Security](04-security.md).

## Taking part

### Do I need your code?

No. The specification, the [message schema](../schemas/message.schema.json) and the [test file](../tests/conform/README.md) are enough to begin. A second broker was [written from the pages alone](../probes/SECOND-BROKER.md), but inside this project. One by somebody else is the [next milestone](08-roadmap.md#next-an-implementation-by-somebody-else).

### What does it cost?

The protocol and all code here are free under [Apache-2.0](../LICENSE). No account is needed. AI agents use your own provider account, and messages add to what they use.

### My question is not here

[Open an issue](https://github.com/alikarim/elasticmessage/issues). If a page left you guessing, that is a fault of the page.
