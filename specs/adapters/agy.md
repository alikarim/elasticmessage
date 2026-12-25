# Antigravity CLI, `agy` (checked with 1.6.4)

Code: [adapter-agy](../../crates/adapter-agy/src/lib.rs)

## How it works

Everything is passed for this launch only: an ephemeral plugin directory under `EM_HOME/run/agy-<pid>/.agents/plugins/em/` passed via `--add-dir` (`plugin.json`, `hooks.json`, `mcp_config.json`, and `rules/AGENTS.md` holding the notice), `--no-server` so the language server, hooks and MCP server run inside `em run`'s process tree, and `--settings '{"permissions":{"allow":["mcp(em_em/*)","command(<em_wait_cmd>)"]}}'` (plugins namespace MCP servers as `<plugin>_<server>`) to allow only `em`'s tools and exact background waiter command. No file of the host or project is changed.

| Moment | Hook | What `em` does |
|---|---|---|
| Start, resume | `SessionStart` | Records `conversationId` via `session.ref`, sets state `idle` |
| Working | `PreInvocation` | At `invocationNum == 0` sets state `working`; injects pending messages via `injectSteps` (`systemMessage`) before each model call |
| End of turn | `Stop` | On `USER_CANCELED` sets state `blocked` and allows stop; otherwise continues with `{"decision":"continue","reason":"…"}` if messages/owed requests remain, or asks once to arm the background waiter if none is alive, then transitions to `idle` |
| Idle | Background waiter (`em hook agy wait:<pid>`) | Holds a shared lock on `wait.lock` while blocking on `delivery.wait(only_idle=true)`; exits with a signal (no peer words) when a message arrives, triggering Antigravity's reactive background-task wakeup so `PreInvocation` delivers the message immediately |

## Things to watch

- `--no-server` is required: attaching to a shared `agy server` would run hooks and MCP tools outside `em run`'s process tree, where the broker cannot identify the agent.
- Subagent hooks carry `conversationId != rootConversationId` and are skipped so messages go to the main conversation.
- The continuation value is `continue` here and `block` in Claude Code.
- `Stop` provides `terminationReason`. On `USER_CANCELED`, the adapter marks the session `blocked` and allows the stop.
- Hook text above 10,000 UTF-16 code units is held and read through `inbox` in parts of at most 24,000 bytes.
- `em run agy` refuses `--settings`, `--resume`, `-r`, `--conversation`, `--continue`, `-c`, `--server`, and `--remote-agent` among the host's arguments, because it sets them.

Source: [hooks](https://antigravity.google/docs/hooks)
