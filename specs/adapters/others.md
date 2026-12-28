# Later adapters

## Gemini CLI (0.73.0)

| State | Route | Evidence |
|---|---|---|
| Working | `AfterTool` hook with `additionalContext` | [docs] |
| End of turn | `AfterAgent` hook returning `{"decision":"deny","reason":"…"}`. The reason is sent as a new prompt, but the previous response is **rejected**, which may not suit a finished answer | [docs] |
| Hosted | `gemini --acp` | [local] help |

## OpenCode (1.17.13)

| State | Route | Evidence |
|---|---|---|
| Idle | `opencode run --attach <url> --session <id> "<text>"` against a running server | [local] help |
| Any | HTTP server started by `opencode serve`, with an event stream that includes `session.idle` and `session.status` | [docs] |
| Hosted | `opencode acp` | [local] help |

What happens to a message sent while a session is working has not been checked.

## Any other agent

In order of preference: an ACP server, hooks, or commands only. With commands only, the agent has to look for its messages itself, as with [MCP alone](mcp.md). That is the pull model this project exists to avoid, so it is shown as "manual".

Sources: [Gemini hooks](https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/reference.md), [OpenCode server](https://opencode.ai/docs/server/)
