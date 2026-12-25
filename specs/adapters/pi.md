# Pi (checked with 1.11.0)

Code: [adapter-pi](../../crates/adapter-pi/src/lib.rs) and its [extension](../../crates/adapter-pi/src/extension.mjs)

## How it works

Everything is passed for this launch only: `--session-id` (or `--session` when resuming), `--append-system-prompt` (the notice), and an ephemeral extension file under `EM_HOME/run/pi-<pid>.mjs` passed via `--extension`. No file of the host or project is changed.

The extension registers `em`'s MCP server for the current session only via `pi.registerMcpServer("em", { ..., exposure: "direct" })` and runs a background waiter process (`em hook pi wait`) scoped to `session_start` / `session_shutdown`.

| Moment | Route | What `em` does |
|---|---|---|
| Start, switch, fork | `session_start` | Reports `sessionId` via `session.ref`, sets state `idle`, starts waiter |
| Working | `before_agent_start`, `turn_end` | State `working`; after a step that used tools, returns pending messages as `custom_message` entries, so that they are in the conversation before the next request to the model |
| Blocking UI prompt | `ui_prompt_start` / `ui_prompt_end` | State `blocked` while a dialog is open; never answers it |
| End of turn | `agent_before_settle` | Appends a `custom_message` entry and returns `continue: true` when messages or owed requests remain |
| Settled / aborted | `agent_settled` | On `aborted: true`, marks `blocked` and stays quiet until the person sends a prompt; otherwise sets `idle` |
| Idle | Waiter (`idle`) | Wakes the session via `pi.sendMessage(..., { deliverAs: "steer", triggerTurn: true })`; if no turn has started after 2 s, sets `idle` again |
| Before each request to the model | `context` | Confirms the messages that this request contains |

## Things to watch

- **A message is confirmed only when it is in what Pi is about to send to the model.** `pi.sendMessage` returns before Pi has taken the message; during a run it only waits in Pi's memory, and is lost if Pi ends. If Pi ends before the confirmation, the broker gives the message again, so it can come twice but is not lost.
- Pi truncates MCP tool text results above 20 KB, so `em mcp` runs with `--page 19000`.
- An aborted run skips `agent_before_settle` and emits `agent_settled` with `aborted: true`.
- `em run pi` refuses `--session`, `--session-id`, `--resume`, `-r`, `--continue`, `-c`, `--fork`, `--no-session`, and `--no-mcp` among the host's arguments, because it sets them.
