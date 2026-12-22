# Proposal: how long a message is good for

**Draft for review. Nothing here is in force or built.** `em/0.2` and its [guarantees](../specs/11-guarantees.md) stay as they are. The rules below would come with a later version, before `em/1.0`.

## The problem

An agent is asked to deploy build 41. It is offline and comes back six hours later. Build 43 is live by then, and the request is still waiting.

`em/0.2` has one limit, `expires_in_s`: the life of a request. With 60 seconds, the old request would not be delivered. But a deployment that began in time and takes ten minutes would end as `expired` while it is still running. One number cannot say both "do not begin late" and "I expect the result by then".

| Kind | Limit in `em/0.2` |
|---|---|
| `ask` | 30 minutes, or what the sender says |
| `task` | None, or what the sender says |
| `inform`, answers | None. An `expires_in_s` has no effect |

**Why before `em/1.0`.** From then on, an older program [ignores a new optional field](../specs/15-versioning.md#from-em10). A safety limit that is silently ignored is worse than none.

## Four limits

| Limit | Question | Chosen by | Where |
|---|---|---|---|
| **Delivery** | Until when may it be handed over? | Sender | `deliver_within_s`, new, any kind |
| **Start** | Until when may the work begin? | Sender | `start_within_s`, new, `task` only |
| **Resolution** | Until when is the outcome expected? | Sender | `expires_in_s`, as today, `ask` and `task` |
| **Retention** | How long are records kept? | Operator of the broker | Not in the message |

- The first three are whole seconds from 1, counted from the moment the first broker stored the message.
- A missing limit means none, except the 30 minutes of an `ask`. So a message without the new fields behaves as before, apart from [what changes](#what-would-change).
- They do not depend on one another. If several have passed, the earliest decides.
- A limit on a kind that cannot have it is refused with `invalid`, not ignored.

The deployment becomes: deliver within 60 seconds, start within 5 minutes, outcome within 30 minutes.

## Rules

### Checking

- **L1.** The broker MUST check a limit in the same transaction as the step that depends on it: a claim, an `accept`, an answer, a retry. It MUST NOT rely on the periodic clock, which only makes sure that somebody is told.
- **L2.** A limit is reached at exactly its moment. At that moment it is too late.
- **L3.** Each step is decided once, by the order of transactions. If `accept` comes first, the task has started. If the limit comes first, `accept` is refused.
- **L4.** Nothing resets a limit: no new claim, retry, restart, new session or forwarding. Once its delivery, start or resolution limit has passed, a request cannot be retried. Whoever still wants it closes it and sends a new one.

### Delivery

- **L5.** After its delivery limit a message MUST NOT be handed over, for the first time or again.
- **L6.** An adapter that holds a text before showing it MUST check again right before. A claim therefore says how much time is left. The adapter counts from when it *asked* for the claim, so a slow answer never adds time.
- **L7.** A confirmation that comes after the limit counts, if the handing over was in time and the [ordinary rule for confirmations](../specs/11-guarantees.md#delivery) allows it.
- **L8.** Giving a request back later, as a reminder, is not a new delivery. The start limit protects against late work.

### Start

- **L9.** With a start limit, `accept` is the permission to begin. The agent MUST NOT begin before the broker has granted it, and the text it is given says so.
- **L10.** The same `accept` sent again is a repeat and is granted again, also after the limit. Its first answer may have been lost.

### Resolution

- **L11. A deadline is not a cancellation.** When it passes, nobody has decided to stop, and nothing has been stopped.
- **L12.** A task that was given out does not end when its resolution limit passes. It becomes `uncertain`: the work may be done, half done, running or never begun. The agent can still say how it ended, and this is recorded as late.
- **L13.** A task that was never given out, and an `ask`, end as `expired`. An `ask` [changes nothing](../specs/02-protocol.md#kinds), so no work is left open.

## What each limit leads to

"Handed over" means at least once since the message was sent, also before a retry.

| Limit passed | Situation | Result | What is known about the work |
|---|---|---|---|
| Delivery | `inform` or answer, never handed over | Delivery `expired` | – |
| Delivery | Any, handed over, not confirmed, lease over | Delivery `expired`. The notice says that it may have been seen | – |
| Delivery | Request, never handed over | Request `expired`, cause `undelivered` | Not begun |
| Delivery | `ask`, handed over, not confirmed, lease over | Stays open until its resolution limit; may still be answered | – |
| Delivery | `task`, handed over before and now waiting to be handed over again: its confirmation was lost, or the person retried it | `uncertain`. Today it would be handed over again | Unknown |
| Start | Never handed over | `expired`, cause `not_started` | Not begun |
| Start | Handed over, not accepted | `expired`, cause `not_started` | No permission was given. If the agent broke L9, the broker cannot know |
| Start | Accepted in time | Nothing changes | Begun |
| Resolution | `ask` | `expired`, cause `unresolved` | – |
| Resolution | `task`, never handed over | `expired`, cause `unresolved` | Not begun |
| Resolution | `task`, handed over or accepted | `uncertain`, cause `unresolved` | Unknown |

What is already `uncertain` stays so when a limit passes. An `escalated` task is treated like an open one.

### Four words that must not be mixed up

| State | Who or what caused it | Was the work stopped? | Later answer |
|---|---|---|---|
| `expired` | A limit, before any permitted work | There was none to stop | Refused. The error tells the agent to report with `inform` anything it did all the same |
| `cancelled` | The requester, or the person by closing | Not proven. The agent is told to stop | Refused, as today |
| `failed` | The agent says that it tried and could not | Yes, by its own account | Refused, as today |
| `uncertain` | An interruption, or a limit after work may have begun | Unknown | Accepted, marked as late if a limit has passed |

## Who is told

| Event | Sender or requester | Receiver |
|---|---|---|
| `inform` not delivered in time | Told, for each receiver | – |
| Request expired, never handed over | Told, with the cause | Nothing. It never saw it |
| Request expired after it was handed over | Told, with the cause | Told that it is no longer wanted, and not to begin |
| Task past its resolution limit | Told that it may still be running and was **not** cancelled | Told that the time is over, and asked to say how it stands |
| **Answer not delivered in time** | The one who answered is told | The requester is told that an answer exists and was not delivered |
| Late outcome of an `uncertain` task | Told, marked as late | – |

- An answer closes its request when the broker stores it, not when it is delivered. **An expired answer never makes a finished request look unanswered.** While it is retained, the person can read it.
- Notices have no delivery limit. Otherwise the news of an expiry could expire.

## Several brokers

*No broker forwards today, and this proposal does not design it. It says what lifetimes would need from it.*

**The message and its hash never change.** The limits are part of the message, as the sender chose them. What has passed of them is not. It travels beside the message:

```json
{ "message": { "id": "msg_…", "deliver_within_s": 60, "…": "…" }, "age_ms": 18250 }
```

- **F1.** `age_ms` is the time since the first broker stored the message. What remains is the limit minus the age. One number serves all limits and also holds when a limit is added later.
- **F2.** The age MUST NOT become smaller on the way. Each broker adds the time it held the message, measured with its own clock.
- **F3.** The way itself takes time that neither side sees alone. The receiving broker asks for the message and adds **the whole time from asking to receiving**. That is never less than the time on the way.
- **F4.** Clocks of different machines are never compared, so they may disagree by any amount. A `created_at` stays for display only.
- **F5.** For each request one broker decides: the one that holds it for the receiver. Another broker that has heard nothing when a limit passes says `uncertain`, not `expired`.
- **F6.** A handover between brokers is confirmed. If the confirmation is lost, the same message is sent again and recognised by its `id`.
- **F7.** A gateway to a protocol that cannot carry a limit MUST refuse the message, or enforce the limit up to its own handover and tell the sender that it ends there.

Errors go one way: a message can expire a little early, by at most the time that F3 adds too much. It does not expire late, as long as each clock runs at the right speed. Both [gRPC](https://grpc.io/docs/guides/deadlines/) and [MQTT 5](https://docs.oasis-open.org/mqtt/mqtt/v5.0/mqtt-v5.0.html) also pass on the time that is left and not a time of day.

**One clock is not simple either.** A broker counts on while its machine sleeps. After a restart it has only the time of day. If that shows a moment before the last one it stored, the time that passed is unknown. A message with a delivery or start limit is then treated as too late.

## Retention

Decided by the operator, so a sender cannot demand it and it is no part of the message. The protocol asks for this much:

- **K1.** A request that is live or with the person MUST NOT be deleted, nor what it refers to.
- **K2.** Deleting MUST NOT look like an outcome. Nobody is told that something expired because it was deleted.
- **K3.** When the text is deleted, a **trace** stays: `id`, sender, final state, and a fingerprint of the content. It lets a late copy be recognised, so it is not carried out a second time.
- **K4.** A trace may be deleted once every copy would be refused for its age. For a message without a limit this never happens, so its trace stays.
- **K5.** A client that repeats a send says how long ago it first tried. Without that, an old copy would look new.

A plain hash of a short text can be guessed by trying. The fingerprint should therefore be made with a secret key that stays in the broker. The larger question of what to delete and when is [D10](../specs/09-open-questions.md#d10-how-long-messages-are-kept).

## Test cases

Times are seconds since the message was stored. D, S and R are the delivery, start and resolution limits. Before anything is built, each becomes a [trace](../tests/behaviour/README.md), except the last group, which needs two brokers or a real clock.

| # | Case | What happens | Expected |
|---|---|---|---|
| 1 | Receiver offline | `task`, D 60. It connects at 59 | Delivered |
| 2 | Same | It connects at 60 | Not delivered. `expired`, `undelivered`; requester told, receiver not |
| 3 | The clock does not run | D 60, no clock run, claim at 61 | Not delivered: L1 |
| 4 | Late confirmation | D 60. Claimed at 58, confirmed at 61 | Delivered |
| 5 | Lost confirmation, `inform` | D 60. Claimed at 58, never confirmed, claim at 64 | Not delivered again; sender told that it may have been seen |
| 6 | Lost confirmation, `task` | As 5 | `uncertain`, not repeated |
| 7 | Text held by an adapter | D 60. Claimed at 57, shown in parts, next part asked for at 60 | The part is not shown |
| 8 | Accept in time | `task`, S 300. `accept` at 299, `done` at 900 | `answered` |
| 9 | **Accept and limit together** | S 300. `accept` at exactly 300 | Refused; `expired`, `not_started`. With the two in either order in the same second, the result is the same |
| 10 | Answer to `accept` lost | S 300. `accept` at 299, the same again at 301 | Granted both times, one start |
| 11 | Work past the deadline | R 1800. Accepted at 10, nothing until 1800 | `uncertain`; requester told "may still be running, not cancelled" |
| 12 | Late outcome | As 11, `done` at 2000 | `answered`, marked as late |
| 13 | Deadline, then cancel | As 11, `cancel` at 1900, `done` at 2000 | `cancelled`; `done` refused |
| 14 | Interrupted work | S 300, R 1800. Accepted at 10, session ends at 20, new session at 30 | `uncertain` at once, as today; still so at 1800 |
| 15 | Retry does not renew | `task`, D 60. Handed over, `uncertain` at 40, the person retries at 50, receiver offline until 70 | Not delivered. `uncertain` again at 60. A second retry at 61 is refused |
| 16 | Expired answer | `ask` answered at 20 with D 30. Requester offline until 100 | Request `answered`; both told that the text was not delivered |
| 17 | Question unanswered | `ask`, no fields. Nothing until 1800 | `expired`, as today |
| 18 | Limit on the wrong kind | `ask` with a start limit | `invalid`, nothing stored |
| 19 | Same limits, sent again | Same `id` and content at 61, D 60 | A repeat, reported as `expired`. No new life |
| 20 | Copy after deletion | Text deleted, trace kept, same `id` arrives | Recognised; not carried out |
| 21 | Broker restarts | D 60. Broker stopped at 10, started at 70 | Expired before anything is handed out |
| 22 | Time of day goes back | D 60. Broker restarts, its clock shows an hour earlier | Treated as too late |
| 23 | Two brokers, clocks an hour apart | D 60. 20 s at the first, 5 s between asking and receiving | 35 s left at the second |
| 24 | Three brokers | D 60. 20 s, 5 s, 20 s, 5 s, then 10 s | Expired at the third. The hash is the same at all three |
| 25 | Handover confirmed late | The second broker takes a `task`, its confirmation is lost, D passes | First broker: `uncertain`. The second decides, and its outcome replaces that |

## What would change

| In `em/0.2` | Would become |
|---|---|
| [The life of a request needs the clock](../specs/12-broker.md#time): until it has run, a late answer still counts | Checked at each step (L1) |
| A `task` with `expires_in_s` that was given out ends as `expired` | It becomes `uncertain` (L12) |
| A `task` whose confirmation was lost [is handed over again](../specs/11-guarantees.md#interruption) | Only within its delivery limit; then `uncertain` |
| The receiver of a request [is not told](../specs/12-broker.md#notices) that it expired | Told, if it was handed over |
| Limits on other kinds [have no effect](../specs/12-broker.md#send) | A limit on the wrong kind is refused |

These are changes of meaning, so they need a new version, `em/0.3`. They also start again the [three months without a change](../specs/15-versioning.md#when-em10-comes) that `em/1.0` asks for.

## What this does not solve

- An agent can begin without permission, or accept and then wait. The broker sees calls, not work.
- An effect outside the broker is not undone, stopped or prevented from happening twice by a limit.
- A limit in the message does not bind a program that is told of it and goes on. It decides what is delivered, granted and reported.
- Nothing here has been tried in a program. The cases were worked through by hand.

## To decide

| # | Question | Proposed | Instead |
|---|---|---|---|
| 1 | What is a task past its resolution limit? | `uncertain`. The state exists, the person already sees it, and a late outcome is still accepted | A new final state. Then a late outcome has nowhere to go |
| 2 | May an answer have a delivery limit? | Yes. Some answers are only true for a while. Both sides are told if it expires | No, answers wait for ever |
| 3 | Is `accept` required when there is a start limit? | Yes. Otherwise the broker cannot tell a late start from an early one | Count the delivery as the start |
| 4 | Must every overdue task go to a person? | Yes, as every `uncertain` one today. Whoever wants fewer sets no resolution limit | Let a requester close its own overdue task: `cancel` already does this |
| 5 | One age, or what is left of each limit? | One age | One number for each limit |

## If it is accepted

As for [every change](../specs/15-versioning.md#how-the-protocol-changes): the pages, then the requirements and traces, then the brokers. The parts about several brokers and retention wait until those are designed. The first part can go alone.
