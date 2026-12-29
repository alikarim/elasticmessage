# Behaviour traces

A way to put the same questions to any broker, and to compare the answers. It needs no agent, socket or clock.

A **driver** is a program around a broker. It reads one JSON object per line and writes one JSON object per line, in the same order, flushing after each. It starts with an empty store and ends at the end of the input. This page says only how to ask. **What the right answer is, the specification says.**

## Vectors

`vectors/` holds one trace per file. The first line says what it is about and which [requirements](../coverage/requirements.toml) it tests; each other line is a question and its answer. [`em-conform --driver DRIVER`](../conform/README.md) asks your broker and names the requirements that it does not keep.

## Every line

`at` is the time in whole seconds. It never goes back. The broker has no other time. `tick` is one run of [its clock](../../specs/12-broker.md#time), which ends sessions, claims and pauses.

**The limits do not wait for a `tick`.** Whatever is over at the `at` of a line acts first, for any message, also if the line only reads or is then refused. Only then does the line do what it asks. In which order they act, [the rules](../../specs/12-broker.md#time) say.

By default, `compare.py random` counts two refusals as agreement because [several errors may be right](../../specs/12-broker.md#which-error). Add `--names` to compare error names too. A driver must exit successfully and return exactly one answer per question, each with just an `ok` value or a nonempty `error` string. Run `python3 tests/behaviour/test_compare.py` to check the comparison tool.

Ids and names have the forms of the [schema](../../schemas/message.schema.json).

The answer is `{"ok": VALUE}`, or `{"error": NAME}` with a name from the [errors](../../specs/02-protocol.md#errors). `VALUE` is `null` where nothing else is said below.

| `op` | Fields | Meaning and `VALUE` |
|---|---|---|
| `open` | `session`, `agent`, `project`, `tasks_from`, `conversation` | The person starts a participant. `session` is a label by which the trace names this session from then on. `conversation` is the host's own id, or `null` if not known. The host is always the same one |
| `conversation` | `session`, `conversation` | The adapter reports the host's id of the conversation |
| `state` | `session`, `state` | The adapter reports `working`, `idle` or `blocked` |
| `send` | `session`, `id`, `kind`, `to`, `parts`, `reply_to`, `timing`, `deliver_within_s`, `start_within_s`, `expires_in_s`, `attempt` | The participant sends a message. `to` can be `[]` for answers. From `reply_to` on, each may be `null` or absent. `VALUE`: `{"id": …, "repeat": true or false}`; `repeat` is true when nothing new was stored. A **repeated** `ask` or `task`, and an `accept`, [say more](#what-send-answers) |
| `pending` | `session` | Is there something to put in now? `VALUE`: true or false. Changes nothing |
| `take` | `session`, `point`, `claim` | `claim` is a label for what is taken here. `VALUE`: a list of items, below; `[]` if there is nothing |
| `confirm` | `session`, `claim` | The host took what was given out under that label. Can come late, twice, or for a label under which nothing was given. A label is used for one take only. `items`: the positions, from 0, in the list which that `take` answered; only these are confirmed. Absent: all. A position without a claim (`with`, `owed`) has no effect |
| `release` | `session`, `claim`, `items` | These were not shown (`delivery.release`). `items` as above |
| `checked` | `session`, `id`, `attempt`, `key`, `found`, `note` | What the receiver found after an interruption (`request.checked`) |
| `tick` | `gone` | The broker's own clock. `gone` lists the sessions whose program no longer exists |
| `retry`, `close` | `id`, `attempt`, `findings` | The person gives the request back, or closes it. `attempt` and `findings` are what the person was shown; `null` or absent if not named. `findings`: a number, or `"all"` for as many as were reported in the present attempt when the line is answered |
| `requests` | – | `VALUE`: `{id: state}` for every request there has ever been |
| `request` | `id`, `session` | One request, as `session` sees it; `null` or absent: the person. `VALUE`: `null` if there is none or it is not in the list of that session, else `{"state", "attempt", "cause", "late", "interrupted", "checked"}`. `cause`: that of the last change of the state, or `null`. `late`: `"late"`, `"unknown"` or `null`. `interrupted`: for the present attempt; `false` for an `ask`. `checked`: `null`, `"asked"`, `"not_done"` or `"unclear"`; absent if the caller may not see it |
| `history` | `id` | Every change of the state of a request in order, `[[second, state, cause], …]`, beginning with `[…, "open", null]`. The second is that of the change, not of its discovery. Giving it back is a change to `open`. `null` if there is no such request |
| `sees` | `session`, `id` | Does the list of requests, closed ones too, show this session the text of this one? `true` or `false`; `null` if the request is not in the list |
| `findings` | `session`, `id` | What the list of requests shows of the findings: `[[attempt, found, note], …]`, oldest first. `null` if the request is not in the list, or the caller may not read them |
| `stored` | `id` | What the stored message says: `from`, `to`, `kind`, `parts`, `reply_to`, `thread` (named by the id of its first message), `hops`, `timing`, `attempt` (1 if not named), and the three limits or `null`. `null` if there is no such message |
| `agents` | – | `VALUE`: `{name: state}` for every participant known, with the state of its latest session |
| `messages` | `session`, `limit`, `side`, `of` | Reads [conversations](../../specs/12-broker.md#reading-conversations). `session` is `null` for the person. `limit` can be `null`. `side` and `of` are both `null`, or `side` is `before` or `after` and `of` a message. `VALUE`: `null` if the person asks and no message `of` is stored; else `{"items": […], "more": BOOL}` with items `{"message": ID}` and `{"notice": ID}`, as below but without other fields |
| `restart` | `computer` | The broker's program ends and starts again on what it stored. With `"computer": true` the computer did: all programs ended, and how long it was off is not known. `at` contains what has surely passed. Afterwards the trace opens new sessions |

In `sees`, `findings`, `request` and `messages`, a `session` of `null` is the person. An `accept` that changes nothing is not a message: `messages` does not list it, and `stored` answers `null`.

## What `send` answers

| Message | `VALUE` |
|---|---|
| A repeated `ask` or `task` | `{"id", "repeat": true, "state", "created_at", "deliver_within_s", "start_within_s", "expires_in_s"}`: `created_at` is a second, and the limits are those that hold, or `null` |
| `accept` | `{"state", "attempt", "left", "why"}`: the state of the request, its present attempt, the whole seconds that are left, or `null` where the answer names no time, and the reason for `0`: `"over"`, `"taken"`, `"too_late"`, else `null` |
| Any other | `{"id", "repeat"}` |

## Items of `take`

In the order in which the text shows them.

| Item | For |
|---|---|
| `{"message": ID, "repeat": BOOL}` | A message being delivered. `repeat`: it is marked as a repeat |
| `{"with": ID}` | A request that is shown again together with the message before it |
| `{"notice": ID}` | A notice from the broker itself. `ID` is the request or message it is about |
| `{"owed": ID, "interrupted": BOOL}` | A request the agent still owes, given to it again. `interrupted`: the text says that it was interrupted |
| `{"check": ID}` | A reminder of a check, without a claim. In an inbox it stands after the `owed` items |

A field that has nothing to say is absent, unless `null` is named here.

| Field | On | Meaning |
|---|---|---|
| `left` | All | The seconds in which the adapter may begin to show it, counted from the handing over, or `null` |
| `attempt` | All | The attempt of the request that it names, from 2 |
| `check_first` | `message`, `with`, `owed` | `true` when the text warns that the work may already be done |
| `late` | `message` with an outcome | `"late"` or `"unknown"`, if it is marked |
| `interrupted` | `message` with an outcome | `true`, if it is marked as after an interruption |
| `open_tasks` | `message`, `notice` | What was given on for an earlier attempt and is still open: `[ID, …]` |
| `state` | `notice`, `check` | The state of the request that it is about, or `null` |
| `says`, `cause` | `notice` | What happened, below, and the cause or `null`. Other notices have neither, and neither has the one that a request is `escalated`, whatever the reason |

| `says` | To the sender |
|---|---|
| `not_seen` | It ended, and it was never handed over |
| `maybe_seen` | It ended, and it may have been seen |
| `running` | The time for the outcome is over. It may still be running and was not cancelled |
| `unclear` | The time for the outcome is over. It is not known what was done |
| `overdue` | The time for the outcome is over, and the person still has it |
| `with_person` | It is with the person now, for another reason |
| `given_back` | The person has given it back |

| `says` | To the receiver |
|---|---|
| `unwanted` | It is no longer wanted; do not begin it |
| `how_does_it_stand` | Say how it stands |
| `person_decides` | The person decides now; do not begin it |
| `check` | Look whether it was done; do not begin it |

Not asked: how the person is told, texts of errors and notices, several brokers, deleting.
