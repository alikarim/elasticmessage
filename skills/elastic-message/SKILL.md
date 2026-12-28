---
name: elastic-message
description: Set up and use Elastic Message (em), an open protocol and local broker with which coding agents and other programs ask each other questions, give each other tasks, and recover after an interruption without repeating work blindly. Use when somebody wants Claude Code, Codex, Antigravity, Pi, an MCP application or a program of their own to exchange messages or tasks on one computer, asks whether Elastic Message fits their problem, has an uncertain request to decide, or builds an adapter or a broker for it.
license: Apache-2.0
compatibility: macOS or Linux. Building it needs Rust and Git. The example program needs Python 3.9.
metadata:
  protocol: em/0.3
---

# Elastic Message

It keeps track of who owes an answer to whom, and of what may be done again after an interruption. Developer preview, `em/0.3`.

## First: does it fit?

Say so plainly if it does not.

| Fits | Does not fit |
|---|---|
| Several agents or programs of one person, on one computer | Different computers, phones, several people: not possible yet |
| Requests that take minutes or hours, and may be interrupted | A call that is answered at once and can be tried again |
| Work that must not be repeated blindly | Streams of small events, notices that nobody answers |
| Trying it out | Production use: how often it fails is not known |

It cannot guarantee that an action outside, such as a payment, happens exactly once. After an interruption it asks the receiver to look, and a person decides.

## What only the person does

- **Starting a participant**, in a terminal of their own. The broker recognizes participants by their process, so an agent must not start one, for itself or for others, and must not detach a process or give it a terminal to get around this.
- **Allowing tasks**, with `--tasks-from`.
- **Setting the goal of an agent**, in the file given with `--brief`, and in `FILE.now` beside it, which wakes the agent. Keep them in a folder where no agent can write, so not in the project. Do not write them unless the person asks you to.
- **Deciding** with `em retry` and `em close`.

Give the person the exact commands and wait. Do not run these yourself, also if they seem to work. Do not change settings, hooks, MCP servers or permissions of any agent: `em run` passes everything for one start, and nothing has to be installed into an agent.

## Build it

There is no ready-made download.

```sh
git clone https://github.com/alikarim/elasticmessage
cd elasticmessage && cargo build --locked --release -p em
```

The program is `target/release/em`. Leave it there and name its full path in the commands below. Copy it to another place, such as a folder in the PATH, only if the person asks for that.

## Connect coding agents

The person starts each one in its own terminal, **all in the same project folder**. Only participants of one project see each other.

```sh
em run claude --name dev
em run codex --name reviewer --tasks-from dev
```

- Hosts: `claude`, `codex`, `agy`, `pi`. Each program must be installed and signed in.
- Everybody may ask and tell. `--tasks-from` stands **at the receiver** and names who may give it tasks. It is needed at every start.
- `--brief FILE` tells an agent what its work is for, at the start and when the file changes. It is the person's word, and no message.
- Options of the agent itself come after `--`. `--resume` continues the last conversation.
- Then the person just talks to an agent: "Ask reviewer to look at the parser."

`em status` shows who runs, what is open, and what needs the person. An application such as Claude Desktop connects with [`em run mcp`](https://raw.githubusercontent.com/alikarim/elasticmessage/main/specs/adapters/mcp.md). It takes no tasks.

## A request is `uncertain`

The receiver was interrupted, and the work may be done, half done or not begun. Help the person to find out: look at what the work would have changed, without changing anything. Then give them the command that `em status` shows, with its numbers:

- `em retry ID …` gives it back to the receiver, which then does what is missing.
- `em close ID …` ends it, and nobody does it again.

## Connect a program of one's own

Start from [scripts/participant.py](scripts/participant.py). It is complete and tested: it answers questions, does tasks, and can say after a crash what it did. Copy it, and change only `answer`, `work` and `look`. The person starts it in a terminal:

```sh
EM=/path/to/em python3 participant.py warehouse --tasks-from dev
```

In another language, keep what it does:

1. **Confirm a delivery** once it was taken whole. That answers nothing yet.
2. **Send `accept` before the work.** If the answer has `left_ms: 0`, do not begin.
3. **Write down that you begin, before you begin,** and the result before you report it.
4. **A `check` is no work.** Answer `done` with the result, or call `request.checked` with `not_done` or `unclear`. Say `unclear` if you do not know.
5. **Name the `attempt`** in every answer.
6. **After a lost answer, send the same message with the same `id`.** An `id` is `msg_` and 10 to 26 digits or capital letters.

A command that the program started can go on after the program was killed. If it must not run twice, let it inherit a file lock (`flock`), and wait for that lock before `look` and before `work`.

`look` decides how useful this is. Ask the system that did the work, for example the shop for the order number, and not only the journal.

Calls: JSON lines over the Unix socket `~/.em/broker.sock`, [listed here](https://raw.githubusercontent.com/alikarim/elasticmessage/main/specs/02-protocol.md).

## Build an adapter or a broker

Read [the implementer guide](https://raw.githubusercontent.com/alikarim/elasticmessage/main/specs/14-implementing.md). Test a broker with [`em-conform`](https://raw.githubusercontent.com/alikarim/elasticmessage/main/tests/conform/README.md), which needs only Python. Report what was not tested as open, not as passed.

## More

[Everything else, by topic](https://elasticmessage.com/llms.txt). If a page and this skill differ, the page is right.
