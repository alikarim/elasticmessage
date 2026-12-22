# Antigravity CLI, `agy` (checked with 1.6.1)

Strong while working, weak while idle.

## Routes

| State | Route | Evidence |
|---|---|---|
| Working | `PreInvocation` hook returning `injectSteps`. It runs before **every** model call, so delivery does not wait for a tool | [docs] |
| End of turn | `Stop` hook returning `{"decision":"continue","reason":"…"}`; `reason` is injected as a system message | [docs] |
| Idle | No documented command for sending to an open conversation | — |
| Idle | `em wait` as a background command whose completion wakes the agent | [untested] Q5; the changelog mentions background wake-ups |
| Hosted | `agy acp` | [local] help |
| Start | `SessionStart` hook returning `injectSteps` | [docs] |

## Plan

1. Attached hooks for start, activity and turn end.
2. For idle, test Q5. If it holds, the `Stop` hook checks that a waiter is alive and, if not, continues the turn once asking the agent to start one. This relies on the model, but the hook verifies it.
3. Otherwise offer hosted mode, and show attached sessions as "cannot be woken while idle".

## Things to watch

- The continuation value is `continue` here and `block` in Claude Code and Codex.
- `Stop` provides `terminationReason`. On `USER_CANCELED`, always allow the stop.
- `continuationActive` marks a turn already continued by a hook. `fullyIdle` is false while background tasks run, and a waiter would keep it false.
- Injected steps stay in the history, so inject only when there is something new. Use `systemMessage`; a `userMessage` would present a peer's text as the person's.
- Hook failures are ignored by the host, so a crash looks like "no messages".
- Hooks load from `.agents/hooks.json` in the workspace or `~/.gemini/config/hooks.json`.
- `agy server` and `--hub` imply a local interface, but it is not documented. Do not build on it.

Source: [hooks](https://antigravity.google/docs/hooks)
