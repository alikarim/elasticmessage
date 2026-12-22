# Kiro CLI (checked with 2.36.0)

The least certain host. The hosted form comes first.

## Routes

| State | Route | Evidence |
|---|---|---|
| Hosted | `kiro-cli acp`: `session/new`, `session/load`, `session/prompt` | [local] help, [docs] |
| Hosted | `kiro-cli serve`: a WebSocket server for the v3 engine, port 8082 by default | [local] help; message format not found |
| Prompt | `UserPromptSubmit` hook output is added to context | [docs] |
| Working | `PostToolUse` hook exists; whether its output reaches the model is unclear | [untested] |
| End of turn | `Stop` hook returning `{"decision":"block"}` | [untested] sources disagree, see below |
| Start | `SessionStart` (V3) or `agentSpawn` (2.x) hook output is added to context | [docs] |

**The disagreement (Q4):** the 2.x reference says a V3 `Stop` command hook can return `{"decision":"block"}` to continue the session. The V3 hooks page lists `Stop` as unable to block. A third-party report on 3.3.0 says exit code 1 was what reached the agent.

## Plan

1. Hosted over ACP, shared with the generic ACP adapter.
2. Test Q4. If it holds, add the attached form with the end-of-turn rule.

## Things to watch

- The engines (`--v2`, `--v3`) differ in hook file format, trigger names and ACP details. The adapter must record which one a session uses.
- Hooks embedded in an agent's configuration (2.x) and standalone hook files (V3) are installed differently.

Sources: [triggers](https://kiro.dev/docs/hooks/types/), [V3 hooks](https://kiro.dev/docs/cli/v3/hooks/), [2.x reference](https://kiro.dev/docs/cli/2x-reference/), [ACP](https://kiro.dev/docs/cli/acp/)
