# Proposal: how long a message is good for

**Draft for review. Nothing here is in force, and no program that you can get has it.** `em/0.2` and its [guarantees](../specs/11-guarantees.md) stay as they are. The rules below would come with a later version, before `em/1.0`.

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
- They do not depend on one another. If several have passed, the one that **took effect** first decides ([when](#checking)). If they take effect at the same moment, what is sure comes before what is in [doubt](#one-clock), and within each the order is delivery, start, resolution. The first that applies names the cause.
- A limit on a kind that cannot have it is refused with `invalid`, not ignored.

The deployment becomes: deliver within 60 seconds, start within 5 minutes, outcome within 30 minutes.

## Rules

### Checking

- **L1.** Before each step that depends on a limit, the broker MUST apply what is over by then, in the same transaction: before a claim, a confirmation, an answer, a retry, a list of requests, and when a session ends or changes its conversation. It MUST NOT rely on the periodic clock, which only makes sure that somebody is told.
- **L2.** A limit is reached at exactly its moment. At that moment it is too late.
- **L17. Whether anybody looks MUST change nothing.** Each limit takes effect at a moment of its own, and all in the order of these moments, also if several are noticed at once. A start or resolution limit takes effect when it is reached. So does a delivery limit, but for a text that is given out, not before its claim ends. If the start limit passes or comes into doubt meanwhile, that comes first.
- **L3.** Each step is decided once, by the order of transactions. If `accept` comes first, the agent may begin. If the limit comes first, `accept` is refused.
- **L4.** Nothing resets a limit: no new claim, retry, restart, new session or forwarding. Once its delivery, start or resolution limit has passed, a request cannot be retried. Whoever still wants it closes it and sends a new one.

### Delivery

- **L5.** After its delivery limit a message MUST NOT be handed over, for the first time or again. **Nor may its receiver see it in any other way**: not in a list of requests, in a notice about it, or quoted in another message. Its sender and the person still see it. In doubt it is hidden as soon as the limit may have passed. **Nothing else hides a text from a list**: without a delivery limit, or before it, the receiver can still read a request that is over.
- **L6.** An adapter that holds a text before showing it MUST check again right before, **and before each further part**. What was begun in time does not make the rest in time. A claim therefore says how much time is left. The adapter counts from when it *asked* for the claim, so a slow answer never adds time.
- **L7.** A confirmation that comes after the limit counts while its claim still runs. Until then the receiver sees the text nowhere else (L5). Once limit and claim are both over, it no longer counts. This is about the delivery limit only: if a start or resolution limit ends the request during a claim, the delivery ends with it, and a later confirmation changes nothing.
- **L8.** Giving a request back later, as a reminder, is not a new delivery. The start limit protects against late work.

### Four events

Being given a text, being shown all of it, accepting and beginning are four things. None proves the next.

| Event | Who says so | How |
|---|---|---|
| Given | The broker | The claim |
| Shown to its end | The adapter, for this attempt | The confirmation |
| Accepted | The agent | `accept` |
| Begun | Nobody. The broker cannot know | – |

- **L16. No permission without a complete delivery.** The broker MUST refuse an `accept` with `denied` unless the present attempt was confirmed. `not_open` would say that the request is over. An earlier attempt does not count. An `accept` or any other answer is no confirmation and does not make a withheld text visible.
- **L18.** An adapter confirms only after all of it was shown. If only the confirmation got lost, it sends it again before it passes on an `accept`. A text that holds several messages is confirmed as a whole, so a task in it can be accepted only when the whole text has been shown.
- **L19.** An interruption is no confirmation either. If it makes a request `uncertain`, a delivery that was not confirmed is then `interrupted` and is not handed over again by itself. Everything else that was not confirmed, such as an `inform` or an answer, is handed over again as today. It is not lost.

| State of a delivery | Meaning |
|---|---|
| waiting | Not given out, or given out and not confirmed yet |
| delivered | Confirmed |
| `interrupted` | Broken off before the confirmation |
| `failed` | All attempts used up, which shows when somebody takes again. A limit or an interruption before that comes first |
| `expired` | Over by a limit, or because the request was closed first |

`uncertain` is not in this list. It is a state of the request: whether the work was done is unknown.

### Start

- **L9.** With a start limit, `accept` is the permission to begin. The agent MUST NOT begin before the broker has granted it, and the text it is given says so.
- **L10. A grant is a permission, not a proof.** It says that the agent may begin. Whether it has begun, the broker cannot know.
- **L11. A grant ends with the start limit, also on its way.** It says how much time is left. The agent counts from when it *asked*, as in L6. If none is left when the answer arrives, it MUST NOT begin, and says that it has not begun. An agent often cannot measure this. Then its adapter works out what is left when the answer is there.
- **L12.** The same `accept` sent again gets the first answer again: when it was granted, that this is a repeat, and how much time is left now. **It is no new permission.** Nothing is left, 0 seconds, if the request is no longer accepted, or if this is not its latest `accept`: after an interruption the person decides. This also holds without a start limit. An agent that knows that it has not begun may begin while time is left. Otherwise it MUST NOT, and says how it stands.

### Resolution

- **L13. A deadline is not a cancellation.** When it passes, nobody has decided to stop, and nothing has been stopped.
- **L14.** A task that was given out does not end when its resolution limit passes. It becomes `uncertain`: the work may be done, half done, running or never begun. The agent can still say how it ended, and this is recorded as late. No other limit makes an outcome late.
- **L15.** A task that was never given out, and an `ask`, end as `expired`. An `ask` [changes nothing](../specs/02-protocol.md#kinds), so no work is left open. **This also ends an `ask` that is `uncertain` or with the person.** No question waits for ever, and none has a late answer.

## What each limit leads to

"Handed over" means at least once since the message was sent, also before a retry.

| Limit passed | Situation | Result | What is known about the work |
|---|---|---|---|
| Delivery | `inform` or answer, never handed over | Delivery `expired` | – |
| Delivery | Any, handed over, not confirmed, lease over | Delivery `expired`. The notice says that it may have been seen | – |
| Delivery | Request, never handed over | Request `expired`, cause `undelivered` | Not begun |
| Delivery | `ask`, handed over, not confirmed, lease over | Stays open until its resolution limit; may still be answered. The requester is told that it may have been seen | – |
| Delivery | `task`, handed over before and now waiting to be handed over again: its confirmation was lost, or the person retried it | `uncertain`. Today it would be handed over again | Unknown |
| Start | Never handed over | `expired`, cause `not_started` | Not begun |
| Start | Handed over, not accepted | `expired`, cause `not_started` | No permission was given. If the agent broke L9, the broker cannot know |
| Start | Accepted in time, since the person last gave it back, also if it is `escalated` now | Nothing changes | Permitted. Whether it began is unknown |
| Start | Accepted before, interrupted, and given back by the person | `uncertain`, cause `not_started` | Unknown. It may have begun the first time |
| Resolution | `ask`, also if it is `uncertain` or `escalated` | `expired`, cause `unresolved` | – |
| Resolution | `task`, never handed over | `expired`, cause `unresolved` | Not begun |
| Resolution | `task`, handed over or accepted | `uncertain`, cause `unresolved` | Unknown |
| Delivery in [doubt](#one-clock) | `ask`, handed over, not confirmed, lease over | As if the limit had passed: stays open | – |
| In doubt | Request with a limit that could still change something: delivery while it is not confirmed, start while it is not accepted | `uncertain`, cause `time_unknown` | Not begun if it was never handed over; otherwise no permission was given |

A `task` that is already `uncertain` stays so when a limit passes. An `escalated` request is treated like an open one.

### Four words that must not be mixed up

| State | Who or what caused it | Was the work stopped? | Later answer |
|---|---|---|---|
| `expired` | A limit, before any permitted work | There was none to stop | Refused. The error tells the agent to report with `inform` anything it did all the same |
| `cancelled` | The requester, or the person by closing | Not proven. The agent is told to stop | Refused, as today |
| `failed` | The agent says that it tried and could not | Yes, by its own account | Refused, as today |
| `uncertain` | An interruption, a limit after work may have begun, or doubt about the time | Unknown | Accepted from a task, marked as late if its resolution limit has passed |

## Who is told

| Event | Sender or requester | Receiver |
|---|---|---|
| `inform` not delivered in time | Told, for each receiver | – |
| Request expired, never handed over | Told, with the cause | Nothing. It never saw it |
| Request expired after it was handed over | Told, with the cause | Told that it is no longer wanted, and not to begin |
| Task past its resolution limit | Told that it may still be running and was **not** cancelled | Told that the time is over, and asked to say how it stands |
| `ask` handed over, not confirmed in time | Told that it may have been seen. It stays open | – |
| Task `uncertain` by its delivery or start limit, or a request by doubt | Told | Nothing. If it accepts, it is refused |
| **Answer not delivered in time** | The one who answered is told | The requester is told that there is an answer to its request, named by the request, and that it was not delivered |
| `cancel` not delivered in time | The requester is told | Told to stop |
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

## One clock

Limits count the time that has passed, also while the computer sleeps. Setting its clock changes none of them. What people read shows the time of day.

- **C1.** While the computer does not restart, a broker MUST know exactly how much time has passed, also after it stopped and started itself.
- **C2.** After a restart of the computer it can be unknown how long it was off. There is always a least that has passed. **There may be no most**: if the time of day cannot be trusted, nothing bounds the time off, and a broker MUST NOT make up a number.
- **C3.** A limit has surely passed if the least has reached it: least ≥ limit, as in L2. It has surely not passed only if there is a most, and that is below it: most < limit. Everything else is **doubt**. Doubt begins when the computer is back, never while it is off. A limit that has surely passed by then decides, whatever else is in doubt.
- **C4.** In doubt, a resolution limit counts as not passed: a little late is better than losing an answer.
- **C5. In doubt, no work begins.** A request is not handed over while its delivery or start limit is in doubt, and no `accept` is granted. It becomes `uncertain`, and the person decides.
  - Only a limit counts that could still change something: delivery until it is confirmed, start until the task is accepted.
  - An `ask` begins no work. If it was handed over at least once, doubt does no more than the limit itself would: it stays open. If nobody was given it, the person decides.
  - If the person retries it while one of these limits is in doubt, this counts as their word that it may still begin, for all limits of the request. From then on the least counts. A retry before that confirms nothing.
  - If the computer restarts again, only what is unknown about the new restart is added. If its length is known, nothing is.
  - A limit that has surely passed cannot be confirmed away.
- **C6.** In doubt, an `inform` or an answer with a delivery limit is not delivered. Both sides are told in the same words as when it expired.

## Retention

Decided by the operator, so a sender cannot demand it and it is no part of the message. The protocol asks for this much:

- **K1.** A request that is live or with the person MUST NOT be deleted, nor what it refers to.
- **K2.** Deleting MUST NOT look like an outcome. Nobody is told that something expired because it was deleted.
- **K3.** When the text is deleted, a **trace** stays: `id`, sender, final state, and a fingerprint of the content. It lets a late copy be recognised, so it is not carried out a second time.
- **K4. Traces must not grow without end.** Each broker sets a longest age for a first arrival, for example 7 days, and MUST refuse an older message that it does not know, with an error that says so. A trace may be deleted once it is older than that, since every copy would then be refused for its age. This limits how late a copy may arrive, not how long the work may take: a request that is live keeps its record (K1).
- **K5.** For this, a client that repeats a send says how long ago it first tried, and a broker that passes a message on sends its age (F1). A client that no longer knows MUST NOT repeat under the same `id`. It asks the person or sends a new request.

**How far this protects.** While the trace exists, the broker recognises a copy by itself, whatever the sender says. After that it relies on the age that it is told. A client or a broker that gives a wrong age, by a mistake or on purpose, can make an old message look new, and it can be carried out twice. So the promise is: within the longest age, a copy creates no second request. After it, this holds only as long as every sender on the way tells the age rightly. Handing the same message over again after a lost confirmation is no copy and stays allowed, within its limits. An effect that must never happen twice needs a check where it happens.

Between programs of one person on one computer this trust is small. **Between machines it has to be settled before anything is passed on** ([decision 8](#to-decide)).

A plain hash of a short text can be guessed by trying. The fingerprint should therefore be made with a secret key that stays in the broker. The larger question of what to delete and when is [D10](../specs/09-open-questions.md#d10-how-long-messages-are-kept).

## Test cases

Times are seconds since the message was stored. D, S and R are the delivery, start and resolution limits. Before anything is built, each becomes a [trace](../tests/behaviour/README.md), except 7, 21 to 27, 29 and 31, which need real programs, a clock that tests can set, or two brokers.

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
| 9 | **Accept and limit together** | S 300. `accept` at exactly 300 | Refused; `expired`, `not_started`. With the two in either order in the same second, the result is the same. If D is 300 as well and it was never handed over, the cause is `undelivered` |
| 10 | Answer to `accept` lost | S 300. `accept` at 299, the same again at 301 | The first answer again: granted at 299, a repeat, the limit has passed. No permission to begin now |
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
| 22 | Clock set back or forward | D 60. An hour back at 10, an hour forward at 20, claim at 59 and at 60 | Delivered at 59, not at 60 |
| 23 | Computer restarts, clock not to be trusted | `task`, S 300. At least 40 seconds have passed, and nothing says how many at most | `uncertain`, not handed over. The person confirms, or closes it |
| 24 | Same, `inform` with D 60 | As 23 | Not delivered; sender told |
| 25 | Two brokers, clocks an hour apart | D 60. 20 s at the first, 5 s between asking and receiving | 35 s left at the second |
| 26 | Three brokers | D 60. 20 s, 5 s, 20 s, 5 s, then 10 s | Expired at the third. The hash is the same at all three |
| 27 | Handover confirmed late | The second broker takes a `task`, its confirmation is lost, D passes | First broker: `uncertain`. The second decides, and its outcome replaces that |
| 28 | Copy older than the longest age | Longest age 7 days, trace deleted, a copy arrives with an age of 8 days | Refused for its age; nothing stored |
| 29 | **Grant arrives too late** | S 300. `accept` granted at 299, the answer reaches the agent at 305 | The agent does not begin and says so. The broker shows: permitted at 299, not begun by the agent's word |
| 30 | Wrong age after deletion | As 28, but the copy claims an age of 0 | Taken for new. This is the limit of the promise, not a success |
| 31 | Accepted after the first of two parts | `task`, D 60. Claimed at 57, one part shown, `accept` at 57 | Refused. From 60 the second part is shown nowhere |
| 32 | Confirmation lost | `task`, D 60. All shown at 10, `accept` at 11 | Refused until the adapter has confirmed again |
| 33 | Confirmation of an earlier attempt | `task`, claimed at 10 and again at 16, the first one confirmed at 17 | Changes nothing. `accept` is refused |
| 34 | **Limit, claim and confirmation** | D 60. Claimed at 58, so the claim runs until 63. Confirmed at 61, 63 or 64, each time first, after the clock, or after somebody listed the requests | At 61 it counts, at 63 and 64 it does not, whoever was first |
| 35 | Expired answer looked up | As 16, the requester lists its requests | It sees that there is an answer, not what it says. The one who answered and the person see it |
| 36 | Broken off, then looked up | D 60. Claimed at 58, not confirmed. Session or conversation ends at 59 to 64 | At 66 the text is not visible, in none of the 12 combinations. If it was confirmed, it is, in all |
| 37 | Attempts used up | Claimed five times, never confirmed | Delivery `failed`, not `interrupted` |
| 38 | Permitted, interrupted, given back, too late | S 300. Accepted at 10, session ends at 20, the person retries at 30 | At 300 `uncertain`, not `expired` |
| 39 | `accept` repeated after a retry | S 300. Accepted at 10, interrupted, retried, delivered again, accepted at 34 | The first `accept` again: nothing left. The second one again: 266 s left at 34 |
| 40 | Start limit during a claim, seen later | D 60, S 62. Claimed at 58, nobody looks until 64 | `expired`, `not_started`: S took effect at 62, D would have at 63 |
| 41 | In doubt, seen only after the limit | S 300. Restart at 40, up to 100 s more may have passed. Nobody looks until 400 | `uncertain`: it was in doubt from 200 |
| 42 | No delivery limit, request over | `ask`, R 60, never handed over. The receiver lists it at 60 | `expired`, and its text can be read |
| 43 | Question, not confirmed in time | `ask`, D 60. Claimed at 58, never confirmed | At 63 still open. The requester is told that it may have been seen |
| 44 | One limit sure, another in doubt | `task`, D 60, S 40. Restart; back at 40, nothing known about the time off | `expired`, `not_started` |
| 45 | In doubt, but delivered | `task`, D 60. Confirmed at 1, restart at 20, nothing known | Stays open; `accept` at 21 is granted. The same if it was claimed before the restart and is confirmed after it |
| 46 | Accepted, then with the person | S 250. Accepted at 2, then silent and `escalated` at 185 | At 250 nothing changes, and the receiver is not told to stop |
| 47 | Cancel not delivered in time | `task` handed over. `cancel` at 2 with D 5, not taken until 8 | The receiver is told to stop, the requester that it was not delivered |
| 48 | Not late | D 30, S 300, R 600. Accepted at 10, interrupted at 400, `done` at 410 | `answered`, not late |
| 49 | No start limit, permission over | `task` without limits. Accepted at 2, interrupted at 5, the same `accept` at 6 | The first answer, and 0 s left |
| 50 | Asked once for each restart | D 40, S 60. Restart at 20, at most 25 s more. `uncertain`; retried at 22. Another restart at 37, nothing known | Open at 36, though S would be in doubt from 35. `uncertain` again at 37 |
| 51 | **Interrupted question** | `ask`, R 60. `uncertain` at 11 | `expired` at 60. An answer at 61 is refused |
| 52 | Answer in doubt | Answer at 2 with D 60. Restart at 10, nothing known | Not delivered. The requester is told that there is an answer to its request; the other, that it was not delivered |
| 53 | Given back, not accepted again | S 60. Accepted at 2, interrupted at 5, retried, delivered again at 7 | At 60 `uncertain`, `not_started`. The receiver is not told |
| 54 | Interrupted `inform` | D 60. Claimed at 1, session ends at 2, new session at 2 | Handed over again |
| 55 | Start limit during a claim | S 60. Claimed at 58, confirmed at 60 | `expired`, `not_started`; the delivery is `expired` |
| 56 | Question in doubt | `ask`, D 60. Claimed at 20, restart at 22, nothing known | At 26 still open, its delivery `expired`, the requester told that it may have been seen |
| 57 | Given back before the doubt | S 300. Restart at 20, at most 100 s more. Interrupted at 30, retried at 31 | Open at 199, `uncertain` at 200 |
| 58 | Restart of known length | S 60. Restart at 20, nothing known; retried at 21. Another restart at 30, exactly 5 s off | Open until 60, then `expired` |
| 59 | Closed, never given out | S 60. `uncertain` by doubt at 20, closed at 21 | The receiver hears nothing |
| 60 | Question in doubt, given to nobody | `ask`, D 60. Restart at 22, nothing known | `uncertain`, `time_unknown` |
| 61 | Question given back, then in doubt | `ask`, D 60. Handed over, `uncertain` at 5, retried at 6, restart at 22, nothing known | As 56: stays open |
| 62 | Time left after two restarts | S 300. Restart at 40, nothing known; retried at 41. Another at 50, at most 100 s more. Accepted at 61 | 139 s left |
| 63 | Sure and in doubt in one second | D 20, R 12. Restart at 5, at most 8 s more | At 12 `expired`, `unresolved` |
| 64 | Two restarts | S 60. Restart at 20, at most 30 s more. Off again from 25, for at least 45 s | Back at 70: `expired`, not `time_unknown` |
| 65 | Claim outlives the limit, start in doubt | D 20, S 60. Claimed at 18. Restart, back at 21, nothing known | `uncertain`, `time_unknown` at 21 |
| 66 | Reminder after the delivery limit | `task`, D 30. Confirmed at 1, not answered | Given back as a reminder at 70 |
| 67 | Attempts used up, then the limit | `task`, D 27. Claimed five times until 20, never confirmed, not taken again | At 27 the delivery is `expired`, not `failed` |
| 68 | Accepted, then in doubt | S 300, R 1800. Accepted at 10, restart at 40, nothing known | Stays accepted; `uncertain`, `unresolved` at 1800 |

### Which case tests which rule

| Rule | Cases |
|---|---|
| L1 – apply what is over before each step | 3, 9, 34 |
| L2 – a limit is reached at its moment | 1, 2, 9, 22 |
| L3 – each step is decided once | 8, 9 |
| L4 – nothing resets a limit | 15, 19 |
| L5 – nothing is handed over or seen after the delivery limit | 2, 5, 35, 36, 42 |
| L6 – an adapter checks before each part | 7 |
| L7 – a late confirmation counts while its claim runs | 4, 34, 55 |
| L8 – a reminder is no new delivery | 66 |
| L9 – no beginning before the grant | 29 |
| L10 – a grant is no proof | None. It says what a grant means, not what a program does |
| L11 – a grant ends on its way too | 29 |
| L12 – a repeated `accept` is no new permission | 10, 39, 49, 62 |
| L13 – a deadline is not a cancellation | 11, 13 |
| L14 – a task given out becomes `uncertain` | 11, 12, 48 |
| L15 – a question ends as `expired` | 17, 51 |
| L16 – no permission without a complete delivery | 31 to 33 |
| L17 – whether anybody looks changes nothing | 34, 36, 40, 41, 65 |
| L18 – a lost confirmation is made good | 32, 33 |
| L19 – an interruption is no confirmation | 36, 54 |
| C1 – exact time without a restart of the computer | 21, 22 |
| C2 – there may be no most | 23 |
| C3 – what is sure and what is in doubt | 23, 41, 44, 63, 64 |
| C4 – doubt does not end an outcome | 68 |
| C5 – in doubt no work begins | 23, 45, 50, 56 to 58, 60 to 62 |
| C6 – in doubt nothing is delivered | 24, 52 |
| [limits](#four-limits)  | 9, 18, 19, 63 |
| [results](#what-each-limit-leads-to)  | 2, 5, 6, 9, 11, 38, 43, 46 |
| [who is told](#who-is-told)  | 2, 16, 43, 47, 53 |
| [states](#four-events)  | 36, 37, 67 |

**Not tested, and not counted as passed:** cases 20, 28 and 30 (deleting), and 25, 26 and 27 (several brokers). So F1 to F7 and K1 to K5 are tested by nothing. For L9, L11 and L12, programs show what a broker and an adapter do. Whether an agent obeys needs live trials.

## Found by a second implementation

The rules for one broker were written a second time from this text alone. Where the text left a choice, the two programs differed, or agreed on something wrong. Each point is decided here, in the rule that is named.

| | Left open | Decided | Rule | Case |
|---|---|---|---|---|
| 1 | Is a text hidden that has no delivery limit, or before it, because its request is over? | No | L5 | 42 |
| 2 | Which `id` names an answer that was not delivered in time? | That of its request | [who is told](#who-is-told) | 16, 52 |
| 3 | What is said when doubt stops an `inform` or an answer? | The same as when it expired | C6 | 24, 52 |
| 4 | Is the requester told when an `ask` was handed over, not confirmed, and its delivery limit passes? | Yes, and it stays open | [results](#what-each-limit-leads-to), [who is told](#who-is-told) | 43 |
| 5 | One limit has surely passed, another only perhaps. Which decides? | The sure one | C3 | 44 |
| 6 | The delivery limit is in doubt, but the delivery is confirmed | Nothing happens | C5 | 45 |
| 7 | Accepted, then `escalated`, and the start limit passes | Nothing changes | [results](#what-each-limit-leads-to) | 46 |
| 8 | Is the receiver told when a task given back to it becomes `uncertain` by the start limit? | No | [who is told](#who-is-told) | 53 |
| 9 | What is the receiver of a `cancel` told that was not delivered in time? | To stop | [who is told](#who-is-told) | 47 |
| 10 | Which limit makes an outcome late? | The resolution limit only | L14 | 48 |
| 11 | How much time is left without a start limit, when the `accept` no longer counts? | None: 0, not "no limit" | L12 | 49 |
| 12 | What does the person's retry in doubt confirm? | All limits of the request | C5 | 50 |
| 13 | Does an `ask` that is `uncertain` ever end? | Yes, at its resolution limit | L15, [results](#what-each-limit-leads-to) | 51 |
| 14 | With which error is an `accept` refused that has no complete delivery? | `denied` | L16 | 31 to 33 |
| 15 | Is an interrupted `inform` or answer lost? | No, it is handed over again | L19 | 54 |
| 16 | When is a delivery `failed`? | When somebody takes again and finds the attempts used up | [states](#four-events) | 37, 67 |
| 17 | Can a claim be confirmed after a start or resolution limit has ended its request? | No | L7 | 55 |
| 18 | Is a `cancel` listed as an answer when the tests ask what is visible? | No | None: about the tests | – |
| 19 | An `ask` was handed over and its delivery limit is in doubt | As if it had passed: it stays open | C5 | 56 |
| 20 | What does a retry confirm before anything is in doubt? | Nothing | C5 | 57 |
| 21 | The computer restarts again after the person's word | Only what is unknown about the new restart counts | C5 | 58 |
| 22 | Can doubt begin while the computer is off? | No, when it is back | C3 | 64 |
| 23 | In the same second one limit is sure and another in doubt | The sure one first | C3, [limits](#four-limits) | 63 |
| 24 | The delivery limit has passed, its claim still runs, the start limit is in doubt | The doubt takes effect first | L17 | 65 |
| 25 | Is a receiver told that a request was closed which it was never given? | No | [`em/0.2`](../specs/12-broker.md#send) | 59 |
| 26 | An `ask` that nobody was given, in doubt about its delivery limit | `uncertain`, the person decides | C5 | 60 |
| 27 | Does "handed over" count from before a retry, also in doubt? | Yes | C5 | 61 |
| 28 | How much time is left after a confirmed doubt and a later restart? | Less only what the later restart leaves unknown | L12, C5 | 62 |

## What would change

| In `em/0.2` | Would become |
|---|---|
| [The life of a request needs the clock](../specs/12-broker.md#time): until it has run, a late answer still counts | Checked at each step (L1) |
| A `task` with `expires_in_s` that was given out ends as `expired` | It becomes `uncertain` (L14) |
| A `task` whose confirmation was lost [is handed over again](../specs/11-guarantees.md#interruption) | Only within its delivery limit; then `uncertain` |
| The receiver of a request [is not told](../specs/12-broker.md#notices) that it expired | Told, if it was handed over |
| An `accept` [counts](../specs/12-broker.md#send) also if the delivery was not confirmed | Refused until it is (L16) |
| Limits on other kinds [have no effect](../specs/12-broker.md#send) | A limit on the wrong kind is refused |

These are changes of meaning, so they need a new version, `em/0.3`. They also start again the [three months without a change](../specs/15-versioning.md#when-em10-comes) that `em/1.0` asks for.

## What this does not solve

- An agent can begin without permission, or accept and then wait. The broker sees calls, not work.
- An effect outside the broker is not undone, stopped or prevented from happening twice by a limit.
- A limit in the message does not bind a program that is told of it and goes on. It decides what is delivered, granted and reported.
- The rules for one broker have been tried in two that were written apart, in an experiment that is not published. **Both come from this project**, so they can share a misunderstanding; on point 13 they did. Nobody outside has implemented the rules. Nothing has been tried with several brokers, with deleting, or with a live agent. Whether a model does not begin when it is told so is not known.

## Decided

By the maintainer on 2026-12-22, for the rules for one broker. The numbers are those of the questions in earlier drafts. A review can still show that one of them is wrong.

| # | Question | Decision | Not chosen |
|---|---|---|---|
| 1 | What is a task past its resolution limit? | `uncertain` if it was handed over, otherwise `expired` (L14, L15) | A new final state. Then a late outcome has nowhere to go |
| 2 | May an answer have a delivery limit? | Yes. Some answers are only true for a while. Both sides are told if it expires | No, answers wait for ever |
| 3 | Is `accept` required when there is a start limit? | Yes, always (L9). Otherwise the broker cannot tell a late start from an early one | Count the delivery as the start |
| 4 | Must every overdue task go to a person? | Yes, if it was handed over and its outcome is still missing. A late outcome is still accepted and settles it. Whoever wants fewer sets no resolution limit | Let a requester close its own overdue task: `cancel` already does this |
| 6 | What happens in doubt after a restart of the computer? | What the doubt affects waits until the person confirms it (C5). Work that was already accepted is not affected. If the person is asked too often, the operator names a most | Take the most that can have passed: nothing is late, but good requests end. Or the least: nothing is lost, but old work can begin |
| 9 | A long text holds a task and other messages. When can the task be accepted? | When all of the text has been shown and confirmed (L16, L18). Simple, and stricter than it has to be | As soon as the task itself was shown. Then an adapter confirms each message by itself |

## To decide

These concern several brokers and deleting. They wait until those are designed.

| # | Question | Proposed | Instead |
|---|---|---|---|
| 5 | One age, or what is left of each limit? | One age | One number for each limit |
| 7 | How long is the longest age for a first arrival? | The operator decides, 7 days if they say nothing | A fixed number for everybody. Then all brokers forget alike |
| 8 | Is the age that a sender tells enough between machines? | Open. Decide together with who may be trusted there | Each sender numbers its messages, and a broker keeps only the highest number of what it has deleted. It then recognises an old message without its age, but a sender must never lose count |

## When it is ready

Two steps, for the rules for one broker. Each has a fixed list, so that reviews have an end. **Neither has been reached.**

### 1. The text is frozen

From then on a rule changes only if a finding shows that it is wrong. It is still a proposal, and `em/0.2` stays in force.

| Criterion | Target |
|---|---|
| A review of the whole, by an outside engineer or an AI model of another family, who has not seen a program for it | Done |
| Its findings | Each one is settled. If a rule was broken, it is corrected, becomes a case, and is reviewed by itself. The whole is reviewed again only if a rule changed |
| Questions 1 to 4, 6 and 9 | Decided and written down |

### 2. The rules become part of the protocol

This needs a new version, and a decision of its own by the maintainer.

| Criterion | Target |
|---|---|
| The text | Frozen, and unchanged since the measurements below. What a change touches is measured again |
| Cases for one broker, 1 to 19, 21 to 24, 29 and 31 to 68 | All pass, in two brokers written apart |
| Each rule L1 to L19 and C1 to C6 that a broker or an adapter can break, deliberately broken | Always noticed by a case. Which break belongs to which rule is written down |
| Random sequences: the same ones for both brokers, each with and without somebody who looks (L17) | At least 10,000. Every disagreement is recorded and explained, and none is left open |
| What a receiver can see (L5), in the same sequences, answers included | Nothing after the limit, unless the broker accepted the confirmation of that attempt for that receiver |
| The cases that need real programs | Pass with a clock that the test sets |
| Live agents that must not begin: after the limit, or without permission | At least 20 trials for each situation and each agent. **None begins** |
| The same agents with a valid permission | They begin. Otherwise the row above shows nothing |

Twenty trials without a wrong start do not show that it cannot happen: up to about one in seven would still fit. All results are published, also bad ones.

Deleting, and several brokers, are not part of either step. Their cases, 20, 25 to 28 and 30, stay open and are not counted as passed.

## If it is accepted

After the second step, as for [every change](../specs/15-versioning.md#how-the-protocol-changes): the pages, then the requirements and traces, then the brokers. The parts about several brokers and retention wait until those are designed. The first part can go alone.
