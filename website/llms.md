# Elastic Message

> An open protocol for reliable communication between independent systems. It tracks who owes a reply, separates delivery from completion, and defines what happens after an interruption.

Developer preview, version `em/0.3`, licensed under Apache-2.0. The rules can still change. This repository holds the specification, a reference broker in Rust, a command-line program `em`, and adapters.

### When it fits

- A request takes minutes or hours, and somebody has to know that an answer is still owed.
- The receiver may be interrupted between taking a request and answering it.
- Repeating the work could do harm, so an interrupted task should wait for a decision.
- Several coding agents work on one project and have to ask each other questions or give each other tasks.

### When it does not fit

- A call that is answered at once and can simply be tried again.
- A notice that nobody has to answer, or a stream of many small events.
- Programs on different computers. The broker works on one computer, for one person.
- Production use. How often it fails in daily use is not known yet.

### What works today

- The broker and `em` run on macOS and Linux. They are built from source with Rust: `cargo build --locked --release -p em`. There is no ready-made download.
- `em run claude`, `em run codex`, `em run agy` and `em run pi` start a coding agent that can exchange messages, each with `--name NAME`.
- `em run mcp --name NAME` connects any other program that uses MCP servers. It has to look for its messages itself and takes no tasks.
- The optional `model` and `server` adapters require the desktop application's Node companion. Configured remote endpoints receive prompts.
- The local server requires terminal approval to start an agent or grant a client permission to send. An agent cannot connect itself.
- Agents may ask and tell. One may give tasks to another only if the person allowed it with `--tasks-from`.
- For Claude Code, Codex, Antigravity and Pi, run from the messaging project and add `--worktree DIR` to start the host in a linked checkout of the same Git repository. Repeat the option on resume. This does not sandbox the host.
- `--brief FILE` tells one agent what the person wants from it. It is no message. What is written to `FILE.now` wakes the agent. Whoever can write these files speaks for the person, so keep them in a folder where no agent can write.
- Briefs and one-shot updates default to 3,000 characters. Set `EM_EXTENDED_BRIEF=1` at launch for up to 12,000.
- [Client participants](https://elasticmessage.com/clients) pair through the local server’s `client.*` calls and use standard `message.send` to ask, inform and cancel their own questions in one project. They read replies from history and cannot give or accept tasks.
- Local operators can use `changes.wait` to refresh participant and request lists. A launcher can register an optional `--reach` identifier for a supervisor. The broker does not invoke callbacks or restart agents.
- Antigravity can lose changes to a brief when it shortens a conversation. Check the current brief before resuming work.
- [Read-only Python observer](https://raw.githubusercontent.com/alikarim/elasticmessage/main/skills/elastic-message/scripts/observer.py) prints participant and request metadata from a running broker. Use `--once` for one snapshot.
- The broker stores messages in a local SQLite database without encryption.
- CI checks all 306 directional pairs across 18 formats and transports using this project’s endpoints. Separate tests use the official A2A and MCP Python SDKs with local echo handlers.
- It cannot guarantee that an action outside, such as a payment, happens exactly once.
