# Behaviour traces

A way to put the same questions to any broker, and to compare the answers. It needs no agent, socket or clock.

A **driver** is a program around a broker. It reads one JSON object per line and writes one JSON object per line, in the same order, flushing after each. It starts with an empty store and ends at the end of the input. This page says only how to ask. **What the right answer is, the specification says.**

## Vectors

`vectors/` holds one trace per file. The first line says what it is about and which [requirements](../coverage/requirements.toml) it tests; each other line is a question and its answer. [`em-conform --driver DRIVER`](../conform/README.md) asks your broker and names the requirements that it does not keep.

## Every line

`at` is the time in whole seconds. It never goes back. The broker has no other time. `tick` is one run of [its clock](../../specs/12-broker.md#time); without a `tick`, the clock has not run.

Where two brokers refuse with different names, the comparison lists it apart, because [several may be right](../../specs/12-broker.md#which-error).

Ids and names have the forms of the [schema](../../schemas/message.schema.json).

The answer is `{"ok": VALUE}`, or `{"error": NAME}` with a name from the [errors](../../specs/02-protocol.md#errors). `VALUE` is `null` where nothing else is said below.

| `op` | Fields | Meaning and `VALUE` |
|---|---|---|
| `open` | `session`, `agent`, `project`, `tasks_from`, `conversation` | The person starts an agent. `session` is a label by which the trace names this session from then on. `conversation` is the host's own id, or `null` if not known. The host is always the same one |
| `conversation` | `session`, `conversation` | The adapter reports the host's id of the conversation |
| `state` | `session`, `state` | The adapter reports `working`, `idle` or `blocked` |
| `send` | `session`, `id`, `kind`, `to`, `parts`, `reply_to`, `timing`, `expires_in_s` | The agent sends a message. `to` is `[]` for answers; the last three may be `null`. `VALUE`: `{"id": …, "repeat": true or false}`; `repeat` is true when nothing new was stored |
| `pending` | `session` | Is there something to put in now? `VALUE`: true or false. Changes nothing |
| `take` | `session`, `point`, `claim` | `claim` is a label for what is taken here. `VALUE`: a list of items, below; `[]` if there is nothing |
| `confirm` | `session`, `claim` | The host took what was given out under that label. Can come late, twice, or for a label under which nothing was given. A label is used for one take only |
| `tick` | `gone` | The broker's own clock. `gone` lists the sessions whose program no longer exists |
| `retry`, `close` | `id` | The person decides |
| `requests` | – | `VALUE`: `{id: state}` for every request there has ever been |
| `agents` | – | `VALUE`: `{name: state}` for every agent known, with the state of its latest session |
| `messages` | `session`, `limit`, `side`, `of` | Reads [conversations](../../specs/12-broker.md#reading-conversations). `session` is `null` for the person. `limit` can be `null`. `side` and `of` are both `null`, or `side` is `before` or `after` and `of` a message. `VALUE`: `null` if the person asks and no message `of` is stored; else `{"items": […], "more": BOOL}` with items `{"message": ID}` and `{"notice": ID}`, as below but without other fields |
| `restart` | – | The broker's program ends and starts again on what it stored |

## Items of `take`

In the order in which the text shows them.

| Item | For |
|---|---|
| `{"message": ID, "repeat": BOOL}` | A message being delivered. `repeat`: it is marked as a repeat |
| `{"with": ID}` | A request that is shown again together with the message before it |
| `{"notice": ID}` | A notice from the broker itself. `ID` is the request or message it is about |
| `{"owed": ID, "interrupted": BOOL}` | A request the agent still owes, given to it again. `interrupted`: the text says that it was interrupted |

The first, second and fourth also have `"check_first": true` when the text warns that the work may already be done.
