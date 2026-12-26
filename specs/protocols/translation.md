# Translation

```
A2A ─▶ gateway ─▶ em ─▶ broker ─▶ em ─▶ adapter ─▶ ACP ─▶ Kiro
       translate in                     translate out
```

Every protocol is translated to `em` and back, never directly to another. Twenty-two protocols need 22 translators this way, and 231 if each pair were translated directly.

## Rules

1. **Nothing is lost silently.** What cannot be carried is attached as a file, or the message is refused. If a detail is dropped, it is named in `meta["em.lost"]` and shown to the person.
2. **Obligations stay in the broker.** If the other side has no such idea, the adapter writes it as text and the broker tracks it.
3. **Approvals are never translated.** Permission and sign-in requests go to the person.
4. **Outside identity is not trusted identity.** A gateway sets `origin`. The broker assigns `from` as the gateway's agent name.
5. **Outside identifiers are kept** in `origin.id`. The same `(origin.source, origin.id)` twice is one message.
6. **No loops.** A gateway MUST NOT send a message back to the source it came from.
7. **Links are passed on, not fetched.** Neither the broker nor a gateway opens a `url` part, since that would let a sender reach the person's private network.

## Requests and results

| `em` | A2A 1.0 | MCP Tasks | ACP | AG-UI |
|---|---|---|---|---|
| `ask` | `SendMessage` | tool call | `session/prompt` | new run |
| `task` | `SendMessage` that creates a `Task` | tool call returning a task | `session/prompt` | new run |
| delivered | `SUBMITTED` | `working` | prompt accepted | — |
| `accept`, `progress` | `WORKING` | `working` | `session/update` | step or text events |
| `ask` with `reply_to` the task | `INPUT_REQUIRED` | `input_required` | text, then turn end | text |
| `reply` | `Message` | result | text, then turn end | text message |
| `done` | `COMPLETED` | `completed` | turn end | run finished |
| `failed` | `FAILED` | `failed` | text, then turn end | run error |
| `decline` | `REJECTED` | `failed`; reason kept, difference lost | text, then turn end | run error; difference lost |
| `cancel` | `CancelTask`, `CANCELED` | `tasks/cancel`, `cancelled` | `session/cancel` | — |
| sign-in needed | `AUTH_REQUIRED` → **person** | input request → **person** | `session/request_permission` → **person** | — |

**Warning for ACP:** a turn ending does not prove that a task is done. The adapter reports `done` only when the agent runs `em done`. Otherwise the end-of-turn rule applies.

**Warning for `session/cancel`:** it stops the whole turn, not one request. The adapter uses it only if that request is the turn's sole purpose. Otherwise it delivers the cancellation as text.

## Content

| `em` part | A2A | MCP | ACP |
|---|---|---|---|
| `text` | `text` | text content | `text` |
| `data` | `data` | structured content | text containing JSON |
| `file` | `raw` or `url`, with `filename` | embedded resource | `resource_link` |
| `url` | `url` | resource link | `resource_link` |

Local paths mean nothing on another machine. A gateway sends the file's content, or refuses the message.

## Streaming

| `em` stream | A2A | AG-UI | SSE / WebSocket binding |
|---|---|---|---|
| first chunk | artifact update | text message start | event |
| next chunk | artifact update, `append` | text message content | event |
| last chunk | `last_chunk` | text message end | event with `final` |

## Events and chat

| Protocol | Into `em` | Out of `em` |
|---|---|---|
| Webhook | `inform`, or `ask` if the person configured that route | Signed POST per message |
| CloudEvents | `source` and `id` to `origin`; `data` to a `data` part | `type` is `em.message.<kind>` |
| MCP Events | — | Event `em.message`; cursor is `seq` |
| MQTT, NATS, AMQP, Kafka | A configured topic becomes `inform` to one agent or room | Room to topic |
| Matrix, XMPP | A verified person's message; not treated as `user` in version 1 | Room to room |

An outside event becomes a request only through a rule the person wrote. By default it is `inform`, so a stranger cannot place an agent under an obligation.

## Payments (x402)

Local agents of one person do not pay each other, so x402 has no place in the core. It fits at the A2A, MCP or HTTP gateway, when a remote agent charges for a task. Not in version 1.

| x402 | `em` |
|---|---|
| Payment required (A2A: `input-required` with `x402.payment.status: payment-required`; MCP: an error result holding `PaymentRequired`; HTTP: status 402) | The task waits. The **person** is asked |
| Payment submitted | Done by the gateway's wallet, never by a model |
| Settlement response | Kept as a receipt in `meta` |
| Payment failed | `failed`, with the reason |

Rules:

1. **Check for a payment before translating.** A2A signals it with `input-required`, which we otherwise turn into an `ask`. Without this check, a bill would reach a model as an ordinary question.
2. **A message never authorizes spending.** The person approves each payment, or sets a limit per payee and per day. The x402 specification leaves budgets to the implementer.
3. **The approval names** the payee, amount, asset, network and task. If one changes, it is void.
4. **Never pay again after a crash.** The task becomes `uncertain`, and the gateway checks settlement first. x402 has a nonce against replaying one signed payment, but a newly signed payment has a new nonce. We found no idempotency key in the three pages we read.
5. **The wallet key** stays in the gateway, out of reach of any agent.

Sources: [x402 v2](https://github.com/x402-foundation/x402/blob/main/specs/x402-specification-v2.md), [A2A transport](https://github.com/x402-foundation/x402/blob/main/specs/transports-v2/a2a.md), [MCP transport](https://github.com/x402-foundation/x402/blob/main/specs/transports-v2/mcp.md)
