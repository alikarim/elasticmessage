# Claude Code (checked with 2.1.354)

Code: [adapter-claude](../../crates/adapter-claude/src/lib.rs)

## How it works

Everything is passed on the command line: `--settings` (hooks, and permission for `em`'s tools), `--mcp-config`, `--append-system-prompt` (the notice), `--session-id` or `--resume`.

| Moment | Hook | What `em` does |
|---|---|---|
| Start, resume | `SessionStart` | State `idle`; a waiter starts |
| The person writes | `UserPromptSubmit` | State `working` |
| Working | `PostToolUse` | Puts pending messages beside the tool result |
| Permission prompt opens | `PermissionRequest` | State `blocked`. No output, so no decision: the prompt stays the person's |
| End of turn | `Stop` | Continues the turn with what is pending or owed; otherwise state `idle` |
| Idle | `asyncRewake` waiter, on `Stop` and `SessionStart` | Exits with code 2 and a **signal**; Claude then calls `inbox` |

The waiter carries no peer text, because Claude Code presents that text as a system reminder.

## Things to watch

- Being woken can count as a new prompt, so the state is already `working` when Claude reads its `inbox`. `inbox` therefore always shows what is owed. Before that was so, it said "nothing is waiting" after a resume, and Claude reasonably distrusted the request and declined it.
- Tool results of subagents are skipped; messages go to the main conversation.
- Hook text is capped at 10,000 characters. Above it, the model gets the first 2,000 and the path of a file. Longer text is therefore read with `inbox`, in parts if need be, and counts as delivered only after its last part: [long messages](../../crates/README.md#long-messages).
- Claude Code ends a turn after 8 continuations in a row; `em` stops at 4.
- `em run claude` refuses `--settings`, `--resume` and `--continue` among the host's arguments, because it sets them.

Sources: [hooks](https://code.claude.com/docs/en/hooks), [channels](https://code.claude.com/docs/en/channels-reference)
