# 06. Interoperability

- [protocols/README.md](protocols/README.md): twenty-two protocols compared, and what `em` takes from each.
- [protocols/translation.md](protocols/translation.md): how each maps to `em`, and what is lost.

## Three ways to connect

| Form | What it does | Examples |
|---|---|---|
| **Binding** | Carries `em` itself over another transport | Unix socket, HTTP + SSE, WebSocket |
| **Adapter** | Puts `em` messages into an agent session | Hooks, Codex queue, ACP |
| **Gateway** | Translates between `em` and another network | A2A, webhooks, MQTT, Matrix |

All three talk to the broker through the same methods. None may bypass its policy.

## Order of work

1. Unix socket binding; hook and Codex adapters.
2. `em mcp`: tools for sending, and an Events server for clients that support `io.modelcontextprotocol/events`.
3. ACP adapter for hosted sessions.
4. HTTP + SSE binding on the loopback address, for a web page.
5. A2A gateway.
6. Others on demand.

## MCP

`em mcp` runs over stdio and offers the commands in [05-interfaces.md](05-interfaces.md) as tools. Core MCP does not start a model turn. The Events extension is designed so that a client can, but none of our four target CLIs is known to support it yet. Claude Code's Channels are a separate, vendor-specific push method in research preview.

## ACP

`agy acp`, `kiro-cli acp`, `gemini --acp` and `opencode acp` exist in the installed versions. The hosted adapter:

1. starts the process and calls `initialize`;
2. calls `session/new`, or `session/load` where supported;
3. sends each batch as `session/prompt` once the previous turn has returned its stop reason;
4. applies the end-of-turn rule itself, by sending another prompt;
5. shows `session/request_permission` to the person, and never answers it from a peer message.

## Network gateways

Anything that listens beyond this machine is off by default and needs authentication. The design for that is not written yet. See D7 in [09](09-open-questions.md).
