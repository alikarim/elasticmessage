# Adapters

## Evidence marks

| Mark | Meaning |
|---|---|
| **[local]** | Seen in the installed program's own help, changelog or generated schema on 2026-12-21 |
| **[docs]** | Stated in the vendor's documentation |
| **[untested]** | Inferred, or the sources disagree |

Built and confirmed live: Claude Code and Codex ([results](../../probes/NATIVE.md)), Antigravity (`agy`) and Pi ([results](https://github.com/alikarim/elasticmessage/pull/8)). Everything about the other hosts is from documents.

| Host | Working | End of turn | Idle | State |
|---|---|---|---|---|
| [Claude Code](claude-code.md) 2.1.354 | hook after a tool | `Stop` hook | waiting hook gives a signal | **built** |
| [Codex](codex.md) 0.178.0 | steer | new turn | new turn | **built** |
| [agy](agy.md) 1.6.4 | `PreInvocation` hook before each model call | `Stop` hook | background waiter (`em hook agy wait`) wakes idle session | **built** |
| [Pi](pi.md) 1.11.0 | `sendMessage` (`steer`) | `agent_before_settle` | `sendMessage` (`triggerTurn`) | **built** |
| [Any program that uses MCP servers](mcp.md) | – | – | – | **built**, with limits: it looks for its messages itself and takes no tasks |
| [Kiro](kiro.md) 2.36.0 | unclear | sources disagree | ACP | not built |
| [Gemini, OpenCode](others.md) | see page | see page | see page | not built |

## What an adapter does

1. Start the host for this launch only: its normal interface, `em`'s tools, the notice. **No file of the host is changed.**
2. Tell the broker the conversation's own id, so it can be resumed.
3. Report `working`, `idle` and `blocked`.
4. At each moment the host allows, take the text and put it in; then confirm.
5. Bring what the person has written with [`--brief`](../05-interfaces.md#what-an-agent-is-there-for), and never as if it came from a participant.
6. End everything it started when `em run` ends, also when `em run` is killed.

An adapter never answers a prompt meant for the person, and never types into a terminal.
