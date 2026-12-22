# Codex (checked with 0.178.0)

Code: [adapter-codex](../../crates/adapter-codex/src/lib.rs)

## How it works

`em run codex` starts Codex's own app-server on a private socket, opens the normal interface on it (`codex --remote`), and connects as a second client. No hooks are used, so nothing has to be trusted or saved. Tools and notice are passed with `-c`.

| Moment | Call |
|---|---|
| Working | `turn/steer` with the id of the running turn. It fails if that turn is over, and the message is offered again |
| Idle | `turn/start` |
| Waiting for an approval, or interrupted by the person | Nothing is delivered |
| Resume | `codex resume <id> --remote …` |

## Things to watch

- A new conversation cannot be followed until its first turn is on disk ("no rollout found"), so the adapter retries.
- When it is asked to stop in the middle of a turn, the app-server first finishes the turn, unseen, with the conversation locked. Measured: 19 s. `em` gives it two seconds. A command it had already started may still run to its end.
- Codex refuses permission options such as `-s` when resuming ("not supported when resuming a remote task"). The conversation keeps the sandbox it had.
- A folder must already be trusted, or Codex asks in its own interface.
- After `/new`, the adapter still follows the first conversation.
- The result of a tool is cut to 10,000 tokens, so `inbox` gives long text in parts. A turn takes the text whole: [long messages](../../crates/README.md#long-messages).
- The app-server is marked experimental. A Codex update can break this adapter; it cannot break the protocol.

Sources: [hooks](https://developers.openai.com/codex/hooks), [app-server](https://developers.openai.com/codex/app-server)
