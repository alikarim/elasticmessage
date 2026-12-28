# Antigravity CLI, `agy` (checked with 1.6.4)

Code: [adapter-agy](../../crates/adapter-agy/src/lib.rs)

## How it works

Everything is passed for this launch only: an ephemeral plugin directory under `EM_HOME/run/agy-<pid>/.agents/plugins/em/` passed via `--add-dir` (`plugin.json`, `hooks.json`, `mcp_config.json`, and `rules/AGENTS.md` holding the notice), `--no-server` so the language server, hooks and MCP server run inside `em run`'s process tree, and `--settings '{"permissions":{"allow":["mcp(em_em/*)","command(<em_wait_cmd>)"]}}'` (plugins namespace MCP servers as `<plugin>_<server>`) to allow only `em`'s tools and exact background waiter command. No file of the host or project is changed.

| Moment | Hook | What `em` does |
|---|---|---|
| Launch | `-i` | Without a prompt of the person's own, the first turn only starts the background waiter |
| First turn, resume | `SessionStart` | Records `conversationId` via `session.ref`, sets state `idle` |
| Working | `PreInvocation` | At `invocationNum == 0` sets state `working`; injects pending messages via `injectSteps` (`systemMessage`) before each model call |
| End of turn | `Stop` | On `USER_CANCELED` sets state `blocked` and allows stop; otherwise continues with `{"decision":"continue","reason":"…"}` if messages/owed requests remain, or asks once to arm the background waiter if none is alive, then transitions to `idle` |
| Idle | Background waiter (`em hook agy wait:<pid>`) | Holds a shared lock on `wait.lock` while blocking on `delivery.wait(only_idle=true)`; exits with a signal (no peer words) when a message arrives, triggering Antigravity's reactive background-task wakeup so `PreInvocation` delivers the message immediately |

## Things to watch

- **No hook runs before the first turn.** A session that had none stayed `starting` and a message to it did not arrive (measured: not in 45 s). So `em` gives a new or resumed session a first turn, which costs one short request to the model.
- **In that first turn the host may not have `em`'s tools yet**: an agent could read a question but not answer it. What arrives meanwhile is delivered in the next turn, which the waiter starts at once.
- **The waiter runs outside the host's sandbox**, which keeps commands from the broker's socket ("operation not permitted"). The `command(<em_wait_cmd>)` rule covers exactly this command, also [outside the sandbox](https://antigravity.google/docs/cli/sandbox). It is given for this launch only. The waiter reads and prints no words of a message.
- A waiter that ends without a message also wakes the agent. If it was asked for less than a minute ago, `em` does not ask again until the next turn, so that a waiter that cannot work does not use up the person's quota.
- After each message the waiter has to be started again, which costs a further request to the model.
- An approval that the person has to give is not reported: the host has no hook for it. The session then shows `working`.
- `--no-server` is required: attaching to a shared `agy server` would run hooks and MCP tools outside `em run`'s process tree, where the broker cannot identify the agent.
- The adapter does not notice when the conversation is shortened. A [brief](../05-interfaces.md#what-an-agent-is-there-for) that was changed since the start can then get lost.
- Subagent hooks carry `conversationId != rootConversationId` and are skipped so messages go to the main conversation.
- The continuation value is `continue` here and `block` in Claude Code.
- `Stop` provides `terminationReason`. On `USER_CANCELED`, the adapter marks the session `blocked` and allows the stop.
- Hook text above 10,000 UTF-16 code units is held and read through `inbox` in parts of at most 24,000 bytes.
- `em run agy` refuses `--settings`, `--resume`, `-r`, `--conversation`, `--continue`, `-c`, `--server`, and `--remote-agent` among the host's arguments, because it sets them.

Source: [hooks](https://antigravity.google/docs/hooks)
