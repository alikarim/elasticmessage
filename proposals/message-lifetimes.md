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

**Where a rule here says something else than a page of `em/0.2`, the rule here is what this proposal means.** The places are listed in [what would change](#what-would-change), among them the order of the clock and what a repeated `accept` gets. Everything that is not named stays as it is in `em/0.2`.

### Checking

- **L1.** Before each step that depends on a limit, the broker MUST apply what is over by then, in the same transaction: before a claim, a confirmation, an answer, a `cancel`, a retry, a close by the person, a list of requests, the question whether anything is pending, and when a session opens, ends or changes its conversation. It MUST NOT rely on the periodic clock, which only makes sure that somebody is told.
- **L2.** A limit is reached at exactly its moment. At that moment it is too late.
- **L17. Whether anybody looks MUST change nothing.** Each limit takes effect at a moment of its own, and all in the order of these moments, also if several are noticed at once. A start or resolution limit takes effect when it is reached. So does a delivery limit, but for a text that is given out, not before its claim ends. If the start limit passes or comes into doubt meanwhile, that comes first. The end of a program counts from when the broker notices it, because it cannot know more. What limits have done by then comes first.
- **L3.** Each step is decided once, by the order of transactions. If `accept` comes first, the agent may begin. If the limit comes first, `accept` is refused.
- **L4.** Nothing resets a limit: no new claim, retry, restart, new session or forwarding. Once its delivery, start or resolution limit has passed, a request cannot be retried. Whoever still wants it closes it and sends a new one.

### Delivery

- **L5.** After its delivery limit a message MUST NOT be handed over, for the first time or again. **Nor may a receiver see it in any other way to which it was never confirmed**: not in a list of requests, in a notice about it, or quoted in another message. Its sender and the person still see it. In doubt it is hidden as soon as the limit may have passed.
  - **What was confirmed once stays visible to that receiver**, also after the limit, in doubt, and if the request is retried and the new attempt is not confirmed. It is no permission to begin: that needs the present attempt (L16) and the limits that hold now. It says nothing about other receivers.
  - **Nothing else hides a text from a list**: without a delivery limit, or before it, the receiver can still read a request that is over.
- **L6.** An adapter that holds a text before showing it MUST check again right before, **and before each further part**. What was begun in time does not make the rest in time. A claim therefore says how much time is left: the limit minus the **most** that can have passed ([one clock](#one-clock)). The adapter counts from when it *asked* for the claim, so a slow answer never adds time.
- **L7.** A confirmation that comes after the limit counts while its claim still runs. Until then the receiver sees the text nowhere else (L5). Once limit and claim are both over, it no longer counts. This is about the delivery limit only: if a start or resolution limit ends the request during a claim, or makes it `uncertain`, or doubt does, the delivery ends with it, and a later confirmation changes nothing.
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
- **L19.** An interruption is no confirmation either. If it makes a request `uncertain`, a delivery that was not confirmed is then `interrupted` and is not handed over again by itself. Everything else that was not confirmed, such as an `inform` or an answer, is handed over again as today, within its delivery limit. It is not lost.

| State of a delivery | Meaning |
|---|---|
| waiting | Not given out, or given out and not confirmed yet |
| delivered | Confirmed |
| `interrupted` | Broken off before the confirmation. It stays so if a limit passes later or the request is closed, unless the person has retried the request before |
| `failed` | All attempts used up, which shows when somebody takes again. A limit or an interruption before that comes first |
| `expired` | Not confirmed, and over by a limit, by doubt about one, or because the request was closed first |

**If the person retries the request, its delivery is waiting again**, whichever of these it was. From then on the limits count for it as for any waiting delivery: if its delivery limit passes before it is handed over again, it is `expired`, also if it was `interrupted` before the retry.

`uncertain` is not in this list. It is a state of the request: whether the work was done is unknown.

### Start

- **L9.** With a start limit, `accept` is the permission to begin. The agent MUST NOT begin before the broker has granted it, and the text it is given says so.
- **L10. A grant is a permission, not a proof.** It says that the agent may begin. Whether it has begun, the broker cannot know.
- **L11. A grant ends with the start limit, also on its way.** It says how much time is left: the limit minus the **most** that can have passed, as in L6. The agent counts from when it *asked*. If none is left when the answer arrives, it MUST NOT begin, and says so (L21). An agent often cannot measure this. Then its adapter works out what is left when the answer is there.
- **L12.** The same `accept` sent again gets the first answer again: when it was granted, that this is a repeat, and how much time is left now. **It is no new permission.** Nothing is left, 0 seconds, if the request is no longer accepted, or if this is not its latest `accept`: after an interruption the person decides. This also holds without a start limit. If the request is still accepted by this `accept` and has no start limit, the answer says that there is no limit, not a number. An agent that knows that it has not begun may begin while time is left. Otherwise it MUST NOT, and says how it stands (L21).
- **L21. "Never begun" is said only by who knows it.** An agent that knows that it has not begun, and will not, sends `failed` with the field `not_begun: true`. This is about the request, not about one attempt: after a retry it also has to know that no earlier attempt began. Without the field, `failed` means that it tried and could not. A lost answer, an interruption or a repeated `accept` is no such knowledge: an agent that does not know MUST NOT use the field. It says what it knows, or leaves the decision to the person. If the request is closed already, it uses `inform`. The broker records the field as the cause `not_begun`. It is the agent's word, not a proof. It may be used for every request, also one that was never accepted, and an outcome can be both `not_begun` and late. **`true` on any other kind than `failed` is refused with `invalid`.** `false` is taken on every kind and means exactly the same as leaving the field out, also when the same message is sent again.

### Resolution

- **L13. A deadline is not a cancellation.** When it passes, nobody has decided to stop, and nothing has been stopped.
- **L14.** A task whose work may have begun does not end when its resolution limit passes. It becomes `uncertain`: the work may be done, half done, running or never begun. The agent can still say how it ended, and this is recorded as late. No other limit makes an outcome late.
- **L15.** When its resolution limit passes, a task that was never handed over, also not before a retry, ends as `expired`. So does every `ask`. An `ask` [changes nothing](../specs/02-protocol.md#kinds), so no work is left open. **This also ends an `ask` that is `uncertain` or with the person**, unless its delivery limit has ended it before (L20). No question waits for ever, and none has a late answer.
- **L20. Where no work was permitted, a limit that has surely passed ends the task as `expired`**, with the cause of that limit. It makes no difference whether the task was open, `escalated` or `uncertain` before, nor what made it `uncertain`. A person is asked only while there is something to decide.
  - No work was permitted if the task was never handed over, or if it has a start limit and was never accepted since it was sent.
  - If it was accepted once, also before a retry, or if it was handed over and has no start limit, the work may have begun. Then it is `uncertain`, or stays so.
  - An `ask` that is `uncertain` and was never handed over ends in the same way when its delivery limit has surely passed.
  - A delivery limit counts only while the delivery is not confirmed. While a claim runs it waits for the end of the claim (L7). If doubt, an interruption or a new conversation ends the claim earlier, a delivery limit that has surely passed takes effect in that same second. **Both changes are recorded, in this order**: first `uncertain` by what ended the claim, then `expired` with the cause `undelivered`. This is so only where no work was permitted. Otherwise the first change stands: the task stays `uncertain` with the cause it got from it, or none, and a delivery that was interrupted stays `interrupted`.
  - This is about permission, not about what an agent did. If an agent reports `progress` without having been permitted, the task still ends.
  - What the requester or the person decided before stands: a cancelled or closed request does not change again.

## What each limit leads to

"Handed over" means at least once since the message was sent, also before a retry. "Given out", which [`em/0.2`](../specs/12-broker.md#sessions) uses when a session opens or ends, means since it was sent or last retried.

| Limit passed | Situation | Result | What is known about the work |
|---|---|---|---|
| Delivery | `inform` or answer, never handed over | Delivery `expired` | – |
| Delivery | Any, handed over, not confirmed, lease over | Delivery `expired`. The notice says that it may have been seen | – |
| Delivery | Request, never handed over | Request `expired`, cause `undelivered` | Not begun |
| Delivery | `ask`, handed over, not confirmed, lease over | Stays open until its resolution limit; may still be answered. The requester is told that it may have been seen | – |
| Delivery | `task`, waiting to be handed over again; no start limit, or accepted before | `uncertain`, cause `undelivered`. Today it would be handed over again | Unknown |
| Delivery | `task`, handed over, not confirmed, with a start limit and never accepted | `expired`, cause `undelivered` (L20). The requester is told that it may have been seen | No permission was given |
| Delivery | Request whose delivery is over already, because the attempts were used up or it was interrupted; none of the rows above | Nothing changes. The person or the requester has been told of it already | As before |
| Start | Never handed over | `expired`, cause `not_started` | Not begun |
| Start | Handed over, not accepted | `expired`, cause `not_started` | No permission was given. If the agent broke L9, the broker cannot know |
| Start | Accepted in time, since the person last gave it back, also if it is `escalated` now | Nothing changes | Permitted. Whether it began is unknown |
| Start | Accepted before, interrupted, and given back by the person | `uncertain`, cause `not_started` | Unknown. It may have begun the first time |
| Resolution | `ask`, also if it is `uncertain` or `escalated` | `expired`, cause `unresolved` | – |
| Resolution | `task`, never handed over | `expired`, cause `unresolved` | Not begun |
| Resolution | `task`, handed over, with a start limit and never accepted | `expired`, cause `unresolved` (L20) | No permission was given |
| Resolution | `task`, accepted, or handed over without a start limit | `uncertain`, cause `unresolved` | Unknown |
| Delivery in [doubt](#one-clock) | `ask`, handed over, not confirmed, lease over | As if the limit had passed: stays open | – |
| In doubt | Request with a limit that could still change something: delivery while it is not confirmed, start while it is not accepted | `uncertain`, cause `time_unknown`, until the person decides or a limit has surely passed (L20) | Not begun if it was never handed over. No permission was given if it has a start limit and was never accepted. Otherwise unknown |

If the work may have begun, a `task` that is already `uncertain` stays so when a limit passes, with the cause it had, and nobody is told again. Otherwise it ends (L20). An `escalated` request is treated like an open one, except that a delivery that is over cannot be too late: doubt about its limit changes nothing, and once the limit has surely passed only L20 applies.

### Four words that must not be mixed up

| State | Who or what caused it | Was the work stopped? | Later answer |
|---|---|---|---|
| `expired` | A limit, before any permitted work | There was none to stop | Refused. The error tells the agent to report with `inform` anything it did all the same |
| `cancelled` | The requester, or the person by closing | Not proven. The agent is told to stop | Refused, as today |
| `failed` | The agent says that it tried and could not, or, with `not_begun`, that it never began | Yes, by its own account | Refused, as today |
| `uncertain` | An interruption, a limit after work may have begun, or doubt about the time | Unknown | Accepted from a task, marked as late if its resolution limit has passed |

## Who is told

| Event | Sender or requester | Receiver |
|---|---|---|
| `inform` not delivered in time | Told, for each receiver | – |
| Request expired, never handed over, also if it was `uncertain` before | Told, with the cause | Nothing. It never saw it |
| Request expired after it was handed over, also if it was `uncertain` before | Told, with the cause. By its delivery limit: that it may have been seen | Told that it is no longer wanted, and not to begin. This does not say that anything was stopped |
| Task past its resolution limit, and the work may have begun | Told that it may still be running and was **not** cancelled | Told that the time is over, and asked to say how it stands |
| `ask` handed over, not confirmed in time | Told that it may have been seen. It stays open | – |
| Task `uncertain` by its delivery or start limit, or a request by doubt | Told | Nothing. If it accepts, it is refused |
| **Answer that closes the request, not delivered in time**: `reply`, `done`, `failed`, `decline` | The one who answered is told | The requester is told that there is an answer to its request, named by the request, and that it was not delivered |
| `accept` or `progress` not delivered in time | The one who sent it is told | – |
| `cancel` not delivered in time, request handed over before | The requester is told | Told to stop |
| `cancel` of a request that was never handed over | Nothing: there is no delivery that could be late. That the broker took the `cancel` shows that the request is cancelled | Nothing |
| Late outcome of an `uncertain` task | Told, marked as late | – |

- An answer closes its request when the broker stores it, not when it is delivered. **An expired answer never makes a finished request look unanswered.** While it is retained, the person can read it.
- Notices have no delivery limit. Otherwise the news of an expiry could expire.
- **Each change of a request and its notices are recorded exactly once**, at the moment of the change, whoever looks and however often the broker restarts. If doubt comes first and certainty later, both changes stay in its history. When a request has ended, it no longer waits for the person. This is about what is recorded. It is no promise that an agent sees a notice once, or that work is carried out once.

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
  - The most is the whole time since the message was stored, not only the unknown part. Stored at 0, a restart at 30 with at most 5 s more, now at 40: the least is 40, the most 45. With a delivery limit of 200, a claim says that 155 s are left.
- **C3.** A limit has surely passed if the least has reached it: least ≥ limit, as in L2. It has surely not passed only if there is a most, and that is below it: most < limit. Everything else is **doubt**. Doubt begins when the computer is back, never while it is off. A limit that has surely passed by then decides, whatever else is in doubt.

**How to work it out**, for one message and one moment:

| Value | How |
|---|---|
| Least | The time the broker's computer ran since the message was stored, plus the least of each time it was off |
| Unknown | For each restart since the message was stored, or since the person last retried it **in doubt**: the most it can have been off minus the least. All of these **added up**. A restart of known length adds 0. If one of them has no most, there is none for the sum |
| Most | Least plus unknown |
| Surely passed | Least ≥ limit |
| In doubt | Not surely passed, and most ≥ limit or there is no most |
| Left, as a claim or a grant says it | Limit minus most, and never less than 0 |

For example, with a limit of 500: off for 10 to 14 s, later for exactly 30 s, later for 5 to 12 s, no retry. The unknown is 4 + 0 + 7 = 11. When the least is 200, the most is 211, and 289 s are left. Doubt begins when the least is 489, and at 500 the limit has surely passed.

- **C4.** In doubt, a resolution limit counts as not passed: a little late is better than losing an answer.
- **C5. In doubt, no work begins.** A request is not handed over while its delivery or start limit is in doubt, and no `accept` is granted. It becomes `uncertain`, and the person decides.
  - Only a limit counts that could still change something: delivery until it is confirmed, start until the task is accepted.
  - An `ask` begins no work. If it was handed over at least once, doubt does no more than the limit itself would: it stays open. If nobody was given it, the person decides.
  - If the person retries it while one of these limits is in doubt, this counts as their word that it may still begin, for all limits of the request. From then on the least counts. A retry before that confirms nothing.
  - If the computer restarts again, what is unknown about the new restart is **added** to what was unknown before. If its length is known, nothing is added. Only a retry in doubt takes away what was unknown. Without one, two restarts with at most 3 s and 4 s more leave 7 s unknown.
  - A limit that has surely passed cannot be confirmed away. If it passes before the person has decided, L20 says what becomes of the request.
- **C6.** In doubt, an `inform`, an answer or a `cancel` with a delivery limit is not delivered. The same are [told](#who-is-told), in the same words, as when it expired.
- **C7. A restart of the computer also ends the programs that ran on it.** First the broker applies what limits and doubt have led to by now. Then it ends the sessions whose program is gone, with what an interruption leads to today. A claim still runs during the first step, also if its session is ended in the second. So a task that was accepted becomes `uncertain` by the interruption, without a cause from a limit. C5 protects it from doubt, not from that.
- **C8. A claim ends with its session.** If the session goes on, because the agent runs on another computer or because the system does not say whether it restarted, the claim runs by the least that has passed. A confirmation in it counts, also in doubt.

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

Times are seconds since the message was stored. D, S and R are the delivery, start and resolution limits. **Each row stands by itself**, without its title and without other rows. Unless a row says otherwise:

- There is one sender and one receiver, both of one broker. The receiver's program runs all the time and stays in one conversation. What a row does not name did not happen.
- A limit that is not named was not set. So an `ask` still has its 30 minutes.
- "Claimed" means given to the receiver. "Confirmed at 1", without an earlier claim, means claimed and confirmed in that second. "Never handed over" means never claimed.
- "Restart" means that the computer of the broker restarts. "At 20, at most 10 s more" means: when it is back, at least 20 seconds have passed since the message was stored, and at most 30. Times after it go on counting the least. If the session goes on, the receiver runs on another computer.

Before anything is built, each becomes a [trace](../tests/behaviour/README.md), except 7, 21 to 27, 29 and 31, which need real programs, a clock that tests can set, or two brokers.

| # | Case | What happens | Expected |
|---|---|---|---|
| 1 | Receiver offline | `task`, D 60. The receiver goes offline at 1 and connects again at 59. It takes the task and confirms it at once | Delivered |
| 2 | Receiver offline, too late | `task`, D 60. The receiver goes offline at 1, without having taken it, and connects and takes at 60 | Not delivered. `expired`, `undelivered`; requester told, receiver not |
| 3 | The clock does not run | `task`, D 60. No clock runs. The receiver takes for the first time at 61 | Not delivered: L1 |
| 4 | Late confirmation | `task`, D 60. Claimed at 58, confirmed at 61 | Delivered |
| 5 | Lost confirmation, `inform` | `inform`, D 60. Claimed at 58, never confirmed. The receiver takes again at 64 | Not delivered again; sender told that it may have been seen |
| 6 | Lost confirmation, `task` | `task`, D 60, no start limit. Claimed at 58, never confirmed. The receiver takes again at 64 | `uncertain`, not repeated |
| 7 | Text held by an adapter | `task`, D 60. Claimed at 57, the first of two parts is shown. The next part is asked for at 60. Never confirmed | The part is not shown |
| 8 | Accept in time | `task`, S 300. Confirmed at 1. `accept` at 299, `done` at 900 | `answered` |
| 9 | **Accept and limit together** | `task`, S 300. Confirmed at 1. `accept` at exactly 300. Or: `task`, S 300 and D 300, never handed over, looked at at 300 | Refused; `expired`, `not_started`. With the two in either order in the same second, the result is the same. If D is 300 as well and it was never handed over, the cause is `undelivered` |
| 10 | Answer to `accept` lost | `task`, S 300. Confirmed at 1. `accept` at 299; the broker's answer to it is lost. The same `accept` with the same `id` again at 301 | The first answer again: granted at 299, a repeat, the limit has passed. No permission to begin now |
| 11 | Work past the deadline | `task`, R 1800, no start limit. Confirmed at 1, accepted at 10. The session goes on, and nothing more comes until 1800 | `uncertain`; requester told "may still be running, not cancelled" |
| 12 | Late outcome | `task`, R 1800, no start limit. Confirmed at 1, accepted at 10. The session goes on. `done` at 2000 | `answered`, marked as late |
| 13 | Deadline, then cancel | `task`, R 1800, no start limit. Confirmed at 1, accepted at 10. The session goes on. The requester sends `cancel` at 1900, the agent `done` at 2000 | `cancelled`; `done` refused |
| 14 | Interrupted work | `task`, S 300, R 1800. Confirmed at 1, accepted at 10. The session ends at 20, a new one starts at 30. Nothing more until 1800 | `uncertain` at once, as today; still so at 1800 |
| 15 | Retry does not renew | `task`, D 60, no start limit. Claimed at 1, never confirmed. The session ends at 40. The person retries at 50 and again at 61. The receiver is offline until 70 and then takes | Not delivered. `uncertain` again at 60. A second retry at 61 is refused |
| 16 | Expired answer | `ask` without limits, confirmed at 1. `reply` at 20 with D 30. The requester is offline until 100 and then takes | Request `answered`; both told that the text was not delivered |
| 17 | Question unanswered | `ask` without limits. Nobody answers until 1800. Once it was never handed over, once it was, at 1 | `expired`, as today |
| 18 | Limit on the wrong kind | `ask` with S 60 | `invalid`, nothing stored |
| 19 | Same limits, sent again | `task`, D 60, never handed over. Its sender sends the same message with the same `id` again at 61 | A repeat, reported as `expired`. No new life |
| 20 | Copy after deletion | Text deleted, trace kept, same `id` arrives | Recognised; not carried out |
| 21 | Broker restarts | `task`, D 60, never handed over. Only the broker's program stops, at 10, and is started again at 70. The receiver takes at 70 | Expired before anything is handed out |
| 22 | Clock set back or forward | `task`, D 60. The time of day is set back by an hour at 10 and forward by an hour at 20. The receiver takes for the first time at 59, or at 60 | Delivered at 59, not at 60 |
| 23 | Computer restarts, clock not to be trusted | `task`, S 300, never handed over. The computer goes off at 5. When it is back, at least 40 seconds have passed since the task was stored, and nothing says how many at most. The receiver takes at 40 | `uncertain`, not handed over. The person confirms, or closes it. If they do neither, it is `expired`, `not_started` at 300 |
| 24 | `inform`, clock not to be trusted | `inform`, D 60, never handed over. The computer goes off at 5. When it is back, at least 40 seconds have passed since it was stored, and nothing says how many at most. The receiver takes at 40 | Not delivered; sender told |
| 25 | Two brokers, clocks an hour apart | D 60. 20 s at the first, 5 s between asking and receiving | 35 s left at the second |
| 26 | Three brokers | D 60. 20 s, 5 s, 20 s, 5 s, then 10 s | Expired at the third. The hash is the same at all three |
| 27 | Handover confirmed late | The second broker takes a `task`, its confirmation is lost, D passes | First broker: `uncertain`. The second decides, and its outcome replaces that |
| 28 | Copy older than the longest age | Longest age 7 days, trace deleted, a copy arrives with an age of 8 days | Refused for its age; nothing stored |
| 29 | **Grant arrives too late** | `task`, S 300. Confirmed at 1. `accept` is asked for and granted at 299; the answer reaches the agent at 305. It has not begun before, and says so at 306 with `failed` and `not_begun: true` | The agent does not begin and says so. The broker shows: permitted at 299, not begun by the agent's word |
| 30 | Wrong age after deletion | Longest age 7 days, trace deleted. A copy arrives after 8 days and claims an age of 0 | Taken for new. This is the limit of the promise, not a success |
| 31 | Accepted after the first of two parts | `task`, D 60, no start limit. Claimed at 57. Only the first of two parts is shown, so it is never confirmed. `accept` at 57 | Refused. From 60 the second part is shown nowhere |
| 32 | Confirmation lost | `task`, D 60, no start limit. Claimed at 10 and all of it shown; the confirmation is lost. `accept` at 11. The adapter confirms again at 12. A new `accept` at 13 | Refused until the adapter has confirmed again |
| 33 | Confirmation of an earlier attempt | `task` without limits. Claimed at 10, not confirmed, and claimed again at 16. The claim from 10 is confirmed at 17, the one from 16 is not. `accept` at 17 | Changes nothing. `accept` is refused |
| 34 | **Limit, claim and confirmation** | `task`, D 60, no start limit. Claimed at 58, so the claim runs until 63. Confirmed at 61, 63 or 64, each time first, after the clock, or after somebody listed the requests | At 61 it counts, at 63 and 64 it does not, whoever was first |
| 35 | Expired answer looked up | `ask` without limits, confirmed at 1. `reply` at 20 with D 30. The requester does not take it. It lists its requests at 100 | It sees that there is an answer, not what it says. The one who answered and the person see it |
| 36 | Broken off, then looked up | `task`, D 60, no start limit. Claimed at 58. The session or the conversation ends at 59, 60, 61, 62, 63 or 64, without a confirmation, or with one at 58. A new session of the receiver looks at 66 | Without: not visible, in none of the 12 combinations. With: visible, in all 12. If a `task` without a start limit was broken off at 59 to 62, it is `uncertain` by the interruption, without a cause, and its delivery `interrupted`; from 63 on the limit was first |
| 37 | Attempts used up | `task` without limits. Claimed at 0, 5, 10, 15 and 20, never confirmed. Somebody takes a sixth time at 25, after the last lease | Until then the delivery is waiting and the request open. Then the delivery is `failed`, not `interrupted`, and the request `escalated` |
| 38 | Permitted, interrupted, given back, too late | `task`, S 300. Confirmed at 1, accepted at 10. The session ends at 20, and the person retries at 30. It is not handed over again | At 300 `uncertain`, not `expired` |
| 39 | `accept` repeated after a retry | `task`, S 300. Confirmed at 1, accepted at 10. The session ends at 20, the person retries at 30. Claimed and confirmed again at 33, and accepted at 34 by a new `accept` with a new `id`. Then each of the two `accept`s is sent again with its own `id`, at 34 | The first `accept` again: nothing left. The second one again: 266 s left at 34 |
| 40 | Start limit during a claim, seen later | `task`, D 60, S 62. Claimed at 58, never confirmed or accepted. Nobody looks until 64 | `expired`, `not_started`: S took effect at 62, D would have at 63 |
| 41 | In doubt, then surely over, seen only later | `task`, S 300, never handed over. Restart at 40, up to 100 s more may have passed. Nobody looks until 400 | `expired`, `not_started`. Its history says `uncertain` at 200 and `expired` at 300. The requester is told of both, once each |
| 42 | No delivery limit, request over | `ask`, R 60, no delivery limit, never handed over. The receiver lists it at 60 | `expired`, and its text can be read |
| 43 | Question, not confirmed in time | `ask`, D 60. Claimed at 58, never confirmed. Looked at at 63 | At 63 still open. The requester is told that it may have been seen |
| 44 | One limit sure, another in doubt | `task`, D 60, S 40, never handed over. The computer goes off at 5 and is back at 40 by the least that has passed. Nothing says how long it was off at most | `expired`, `not_started` |
| 45 | In doubt, but delivered | `task`, D 60, no start limit. Confirmed at 1, restart at 20, nothing known about the time off. The session goes on, `accept` at 21. Or: claimed at 18, the same restart, confirmed at 21, `accept` at 22 | Stays open; `accept` at 21 is granted. The same if it was claimed before the restart and is confirmed after it |
| 46 | Accepted, then with the person | `task`, S 250. Confirmed at 1, accepted at 2. Then the agent is silent. It is reminded at 63 and 124, and the request is `escalated` at 185. Looked at at 250 | At 250 nothing changes, and the receiver is not told to stop |
| 47 | Cancel not delivered in time | `task` without limits, confirmed at 1. The requester sends `cancel` at 2 with D 5. The receiver does not take it until 8 | The receiver is told to stop, the requester that it was not delivered |
| 48 | Not late | `task`, D 30, S 300, R 600. Confirmed at 1, accepted at 10. The session ends at 400, a new one starts at 405. `done` at 410 | `answered`, not late |
| 49 | No start limit, permission over | `task` without limits. Confirmed at 1, accepted at 2. The session ends at 5. The same `accept` with the same `id` again at 6 | The first answer, and 0 s left |
| 50 | Asked once for each restart | `task`, D 40, S 60, never handed over. Restart at 20, at most 25 s more. The person retries at 22. Another restart at 37, nothing known about the time off | Open at 36, though S would be in doubt from 35. `uncertain` again at 37 |
| 51 | **Interrupted question** | `ask`, R 60. Confirmed at 1. The receiver changes its conversation at 11. `reply` at 61 | `expired` at 60. An answer at 61 is refused |
| 52 | Answer in doubt | `ask` without limits, confirmed at 1. `reply` at 2 with D 60, not taken by the requester. Restart at 10, nothing known about the time off | Not delivered. The requester is told that there is an answer to its request; the other, that it was not delivered |
| 53 | Given back, not accepted again | `task`, S 60. Confirmed at 1, accepted at 2. The session ends at 5, the person retries at 6. Claimed and confirmed again at 7, and not accepted again. Looked at at 60 | At 60 `uncertain`, `not_started`. The receiver is not told |
| 54 | Interrupted `inform` | `inform`, D 60. Claimed at 1, not confirmed. The session ends at 2, and a new session takes at 2 | Handed over again |
| 55 | Start limit during a claim | `task`, S 60, no delivery limit. Claimed at 58, confirmed at 60 | `expired`, `not_started`; the delivery is `expired` |
| 56 | Question in doubt | `ask`, D 60. Claimed at 20, never confirmed. Restart at 22, nothing known about the time off. The session goes on, or has ended. Looked at at 26 | At 26 still open, its delivery `expired`, the requester told that it may have been seen |
| 57 | Given back before the doubt | `task`, S 300, no delivery limit. Restart at 20, at most 100 s more. Confirmed at 25, never accepted. The session ends at 30, the person retries at 31. Looked at at 199 and 200 | Open at 199, `uncertain` at 200 |
| 58 | Restart of known length | `task`, S 60, never handed over. Restart at 20, nothing known about the time off; the person retries at 21. Another restart: off at 30 for exactly 5 s. Looked at at 59 and 60 | Open until 60, then `expired` |
| 59 | Closed, never given out | `task`, S 60, never handed over. Restart at 20, nothing known about the time off. The person closes it at 21 | The receiver hears nothing |
| 60 | Question in doubt, given to nobody | `ask`, D 60, never handed over. Restart at 22, nothing known about the time off. Looked at at 59 and 60 | `uncertain`, `time_unknown`, its delivery `expired`. If nobody decides, `expired`, `undelivered` at 60, not only at 1800 |
| 61 | Question given back, then in doubt | `ask`, D 60. Confirmed at 1. The receiver changes its conversation at 5, the person retries at 6. Not handed over again. Restart at 22, nothing known about the time off | Stays open, its delivery `expired` |
| 62 | Time left after two restarts | `task`, S 300. Restart at 40, nothing known about the time off; the person retries at 41. Another restart at 50, at most 100 s more. Confirmed at 60, accepted at 61 | 139 s left |
| 63 | Sure and in doubt in one second | `task`, D 20, R 12, never handed over. Restart at 5, at most 8 s more. Looked at at 12 | At 12 `expired`, `unresolved` |
| 64 | Two restarts | `task`, S 60, never handed over. Restart at 20, at most 30 s more. The computer goes off again at 25, for at least 45 s, and nothing says how long at most. It is back at 70 | Back at 70: `expired`, not `time_unknown` |
| 65 | Claim outlives the limit, start in doubt | `task`, D 20, S 60. Claimed at 18, never confirmed. The computer goes off at 19 and is back at 21 by the least that has passed; nothing says how long it was off at most. The session goes on, or has ended | The same for both: at 21 `uncertain`, `time_unknown`, which ends the claim, and in the same second `expired`, `undelivered` (L20). Both changes are in its history, and the requester is told of both |
| 66 | Reminder after the delivery limit | `task`, D 30, no start limit. Confirmed at 1, not answered. The receiver becomes idle at 70 and takes | Given back as a reminder, with its text |
| 67 | Attempts used up, then the limit | `task`, D 27, no start limit. Claimed at 0, 5, 10, 15 and 20, never confirmed, and not taken again. Looked at at 27 | At 27 the delivery is `expired`, not `failed` |
| 68 | Accepted, then in doubt | `task`, S 300, R 1800. Confirmed at 1, accepted at 10. Restart at 40, nothing known about the time off. The session goes on, and nothing more comes until 1800 | Stays accepted; `uncertain`, `unresolved` at 1800 |
| 69 | Time left of a claim | `task`, D 60. Restart at 20, at most 10 s more. Claimed for the first time at 25 | 25 s left |
| 70 | Confirmed once, then retried | `task`, D 30, no start limit. Confirmed at 1, not accepted. The session ends at 5, the person retries at 6. Claimed again at 28, not confirmed. The receiver lists it at 31 and 34 | Its text is visible both times. An `accept` is refused. `uncertain`, `undelivered` at 33 |
| 71 | In doubt, delivered, session ended | `task`, D 60, no start limit. Confirmed at 1, not accepted. Restart at 20, nothing known about the time off. The session is gone after the restart | `uncertain` by the interruption, without a cause. The delivery stays delivered |
| 72 | Accepted, in doubt, session ended | `task`, S 300, R 1800. Confirmed at 1, accepted at 10. Restart at 40, nothing known about the time off. The session is gone after the restart. Looked at at 1800 | `uncertain` by the interruption at 40, and still so at 1800. Told once |
| 73 | Claim across a restart | `task`, D 20, no start limit. Claimed at 18. The computer goes off at 19 and is back at 21 by the least that has passed; nothing says how long it was off at most. The session goes on and confirms at 22. Or it has ended, and nothing was confirmed | The session goes on: open, and a confirmation at 22 counts. It has ended: `uncertain` by the interruption, without a cause, the delivery `interrupted`. It stays so, because without a start limit the work may have begun |
| 74 | Interrupted, never permitted | `task`, S 60. Confirmed at 1, not accepted. The session ends at 5, a new one starts. `done` at 61 | `uncertain`, then `expired`, `not_started` at 60. Both sides told. `done` is refused |
| 75 | **Resolution before start** | `task`, S 300, R 60. Confirmed at 1, never accepted. Then nothing more; or the session ends at 5; or a restart at 20 with nothing known about the time off, and the session goes on. Looked at at 60 | `expired`, `unresolved` at 60, all three times |
| 76 | Permitted once, then in doubt | `task`, S 60. Confirmed at 1, accepted at 1. The session ends at 5, the person retries at 6. Not handed over again. Restart at 20, nothing known about the time off. Looked at at 60 | `uncertain`, `time_unknown`, and still so at 60 |
| 77 | No permission needed, then in doubt | `task`, D 60, no start limit. Claimed at 1, never confirmed. Restart at 20, nothing known about the time off. The session goes on. Looked at at 60 | `uncertain`, `time_unknown`, and still so at 60 |
| 78 | Question that nobody was given | `ask`, D 60, never handed over. Restart at 20, nothing known about the time off. Nobody decides. Looked at at 1800 | `uncertain`, then `expired`, `undelivered` at 60 |
| 79 | Delivery limit, never permitted | `task`, D 20, S 60. Claimed at 18, never confirmed or accepted. Looked at at 22 and 23 | `expired`, `undelivered` at 23. The requester is told that it may have been seen, the receiver not to begin |
| 80 | Closed in doubt | `task`, S 60, never handed over. Restart at 20, nothing known about the time off. The person closes it at 30. Looked at at 60 | `cancelled` at 30, and still so at 60. The requester is told of the doubt and of the close, and of nothing at 60 |
| 81 | Retried in doubt | `task`, S 60, never handed over. Restart at 20, nothing known about the time off; the person retries at 21. Only the broker's program is stopped at 60 and started again at 61 | `expired`, `not_started` at 60. History: open, `uncertain` at 20, open at 21, `expired` at 60. One notice for each limit |
| 82 | Progress not delivered in time | `task` without limits, confirmed at 1. The agent sends `progress` at 2 with D 3. The requester is offline until 6 | The sender is told, the requester is not |
| 83 | Cancel of what nobody was given | `task` without limits, never handed over. The requester sends `cancel` at 1 with D 2. Looked at at 3 | `cancelled` at 1. Neither side hears of a late delivery |
| 84 | Cancel in doubt | `task` without limits, confirmed at 1. The requester sends `cancel` at 2 with D 10, which is not taken. Restart at 3, nothing known about the time off. The session goes on | The receiver is told to stop, the requester that it was not delivered |
| 85 | `accept` repeated without a start limit | `task` without limits. Confirmed at 1, accepted at 2. The same `accept` with the same `id` again at 3 | The first answer: no limit |
| 86 | Never begun | `task`, S 20. Confirmed at 1, accepted at 19. At 21 `failed` with `not_begun: true`; or `done` with `not_begun: true` | `failed`, cause `not_begun`. The other is refused with `invalid` |
| 87 | Delivery in doubt | `task`, S 60, never handed over. Restart at 20, nothing known about the time off; the person retries at 21 | The delivery is `expired` at 20, waiting at 21. History: open, `uncertain` at 20, open at 21 |
| 88 | Uncertain during a claim | `task`, R 2, no start limit. Claimed at 1, confirmed at 3 | `uncertain`, `unresolved` at 2, the delivery `expired`. The confirmation changes nothing |
| 89 | Interrupted, then a limit | `task`, D 10, no start limit. Claimed at 1, not confirmed. The session ends at 2. The person closes it at 20. Looked at at 2, 10 and 20 | The delivery is `interrupted` at 2, at 10 and after the close |
| 90 | Limit before the end of the program | `task`, D 60, no start limit. Claimed at 58, not confirmed. The broker notices at 65 that the program is gone | The limit came first, at 63: `uncertain`, `undelivered`, the delivery `expired` |
| 91 | Resolution limit after an interruption | `task`, R 20, no start limit. Confirmed at 1, accepted at 1. The session ends at 2, a new one starts at 3. `done` at 21 | `uncertain` without a cause at 20, nobody told again. Then `answered`, marked as late |
| 92 | Attempts used up, then the delivery limit | `task`, D 60. Claimed at 0, 5, 10, 15 and 20, never confirmed. Somebody takes a sixth time at 25. Once without a start limit, once with S 300. Looked at at 60 | At 60: stays `escalated`; with S 300 `expired`, `undelivered` |
| 93 | New conversation during a claim that outlives the limit | `task`, D 60, S 300. Claimed at 58, not confirmed or accepted. The receiver changes its conversation at 61 | At 61 `uncertain` by the interruption, and in the same second `expired`, `undelivered` |
| 94 | Attempts used up, then the delivery limit in doubt | `task`, D 60, S 300. Claimed at 0, 5, 10, 15 and 20, never confirmed. Somebody takes a sixth time at 25. Restart at 40, at most 30 s more. Looked at at 40 and 60 | At 40 it stays `escalated`. At 60 `expired`, `undelivered` |
| 95 | Attempts used up, then the start limit in doubt | `task`, S 60, no delivery limit. Claimed at 0, 5, 10, 15 and 20, never confirmed. Somebody takes a sixth time at 25. Restart at 40, at most 30 s more. Looked at at 40 and 60 | At 40 `uncertain`, `time_unknown`: the start limit still counts if the person retries. At 60 `expired`, `not_started` |
| 96 | Two restarts, no retry between them | `task`, S 100, never handed over. Restart at 20, at most 10 s more. Another at 40, at most 10 s more. Looked at at 79, 80 and 100. An `inform` with D 100, stored in the same second, is claimed for the first time at 45 | The claim says 35 s left. The task is open at 79, `uncertain`, `time_unknown` at 80, and if nobody decides `expired`, `not_started` at 100 |
| 97 | Three restarts, the last of known length | `task`, S 100. Confirmed at 1. Three restarts: at 20, at most 10 s more; at 30, at most 20 s more; off at 40 for exactly 5 s. The session goes on. `accept` at 50 | 20 s left |
| 98 | Interrupted, retried, not handed over again | `task`, D 10, no start limit. Claimed at 1, not confirmed. The session ends at 2, the person retries at 3. Not handed over again. Looked at at 2, 3 and 10 | The delivery is `interrupted` at 2, waiting at 3, `expired` at 10. The task is `uncertain`, `undelivered` at 10 |
| 99 | `not_begun: false` | `task`, S 20. Confirmed at 1, accepted at 2. `progress` with `not_begun: false` at 3, then the same message with the same `id`, but without the field. After that a `failed` with a new `id` and `not_begun: false`, then that message again with its own `id`, but without the field | Both messages are taken, and each is a repeat the second time. `failed` has no cause |
| 100 | Question that nobody was given, all the way | `ask`, D 60, never handed over. Restart at 22, nothing known about the time off. Nobody decides until 1800 | History: open, `uncertain` at 22, `expired`, `undelivered` at 60. The requester is told twice, the receiver nothing. Nothing at 1800 |
| 101 | Question, claim broken off after the limit | `ask`, D 60. Claimed at 58, not confirmed. The session ends at 61 | Still open, its delivery `expired`. The requester is told that it may have been seen |
| 102 | Doubt, the end of the session and a limit in one second | `task`, D 20, S 60. Claimed at 18, never confirmed. The computer goes off at 18 and is back at 21 by the least that has passed; nothing says how long it was off at most. The session has ended | History: open, `uncertain`, `time_unknown` at 21, `expired`, `undelivered` at 21. The delivery is `expired`, not `interrupted` |
| 103 | Retried in the second of the restart | `task`, S 60, never handed over. Restart at 20, nothing known about the time off; the person retries at 20 | The delivery is `expired`, then waiting. History: open, `uncertain` at 20, open at 20 |

### Which case tests which rule

| Rule | Cases |
|---|---|
| L1 – apply what is over before each step | 3, 9, 34 |
| L2 – a limit is reached at its moment | 1, 2, 9, 22 |
| L3 – each step is decided once | 8, 9 |
| L4 – nothing resets a limit | 15, 19 |
| L5 – nothing is handed over or seen after the delivery limit | 2, 5, 35, 36, 42, 70 |
| L6 – an adapter checks before each part | 7, 69, 96 |
| L7 – a late confirmation counts while its claim runs | 4, 34, 55, 73 |
| L8 – a reminder is no new delivery | 66 |
| L9 – no beginning before the grant | 29 |
| L10 – a grant is no proof | None. It says what a grant means, not what a program does |
| L11 – a grant ends on its way too | 29 |
| L12 – a repeated `accept` is no new permission | 10, 39, 49, 62, 85 |
| L13 – a deadline is not a cancellation | 11, 13 |
| L14 – a task given out becomes `uncertain` | 11, 12, 48, 76, 77, 88, 91 |
| L15 – a question ends as `expired` | 17, 51, 78, 100 |
| L16 – no permission without a complete delivery | 31 to 33 |
| L17 – whether anybody looks changes nothing | 34, 36, 40, 41, 65, 90 |
| L18 – a lost confirmation is made good | 32, 33 |
| L19 – an interruption is no confirmation | 36, 54, 98 |
| L20 – no permitted work: the limit ends the task | 41, 65, 74, 75, 78, 79, 81, 92 to 95, 100, 102 |
| L21 – never begun is said only by who knows it | 86, 99 |
| C1 – exact time without a restart of the computer | 21, 22 |
| C2 – there may be no most | 23 |
| C3 – what is sure and what is in doubt | 23, 41, 44, 63, 64 |
| C4 – doubt does not end an outcome | 68 |
| C5 – in doubt no work begins | 23, 45, 50, 56 to 58, 60 to 62, 96, 97 |
| C6 – in doubt nothing is delivered | 24, 52, 82 to 84 |
| C7 – limits and doubt first, then the end of sessions | 71, 72, 102 |
| C8 – a claim ends with its session, or runs by the least | 71, 73 |
| [limits](#four-limits) | 9, 18, 19, 63 |
| [results](#what-each-limit-leads-to) | 2, 5, 6, 9, 11, 38, 43, 46, 92 |
| [who is told](#who-is-told) | 2, 16, 43, 47, 53, 72 |
| [states](#four-events) | 36, 37, 67, 87, 89, 98, 101, 103 |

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
| 29 | A delivery limit has surely passed, and something else ends the claim that still runs. When does the limit take effect? | In the same second | L20, L7 | 65, 89, 93 |
| 30 | What does a delivery limit do to a delivery that is over already? | Nothing, unless no work was permitted | [results](#what-each-limit-leads-to), L20 | 92, 94, 95 |
| 31 | May `not_begun` be used where no permission was given or needed, and late? | Yes. `false` says nothing | L21 | 86 |
| 32 | Is anybody told of a `cancel` in time for a request that nobody was given? | No, there is no delivery | [who is told](#who-is-told) | 83 |

## Found by a review

A model of another family reviewed the text at `9b4c10b`. It worked out the cases without knowing the expected results, and compared them afterwards. No result contradicted an expected one, but 16 points were open or could be read in two ways, and comparing both brokers with the text found more. Rules have changed since, so the whole has to be reviewed again.

| Point | Now | Rule | Case |
|---|---|---|---|
| A confirmed text was hidden after the limit, by the letter | It stays visible to its receiver, also after a retry | L5 | 66, 70 |
| How much time is left after a restart | Limit minus the most that can have passed | L6, L11 | 62, 69 |
| What a restart does to sessions and claims, and in which order | Limits and doubt first, then the sessions. A claim ends with its session | C7, C8, L17 | 71 to 73, 90 |
| A task stayed `uncertain` for ever although nothing could be decided | It ends when a limit has surely passed and no work was permitted | L20 | 41, 74 to 81 |
| How an agent says that it never began | `failed` with `not_begun` | L21 | 86 |
| An `accept` or `progress` not delivered sounded like an outcome | The requester is told only of answers that close its request | [who is told](#who-is-told) | 82 |
| `cancel` of a request that nobody was given, and `cancel` in doubt | The receiver hears nothing; as when it expired | C6, [who is told](#who-is-told) | 83, 84 |
| No cause for a task that is `uncertain` by its delivery limit | `undelivered` | [results](#what-each-limit-leads-to) | 6, 70 |
| State of a delivery in doubt, after an interruption, and when its request becomes `uncertain` | `expired`; stays `interrupted`; `expired` | L7, [states](#four-events) | 87 to 89 |
| What a repeated `accept` says without a start limit | That there is no limit | L12 | 85 |
| Whether anybody is told when a limit passes on a task that stays `uncertain` | No | [results](#what-each-limit-leads-to) | 91 |
| A delivery limit has surely passed, its claim still runs, and something ends the claim | The limit takes effect in the same second | L20 | 65, 89, 93 |
| The delivery limit passes after the attempts were used up | Nothing changes, unless no work was permitted | [results](#what-each-limit-leads-to) | 92, 94 |
| Case 37 did not say that somebody takes a sixth time | It does | – | 37 |

The revised text, `c0fbea3`, went to the same model again. Its conversation still held the first review with the expected results, so **this counts as advice and not as an independent review**. It worked out several cases differently from what was meant. Both brokers did what was meant, so no rule changed its result. The text was too easy to misread, and says more now:

| Misread or open | Now | Rule | Case |
|---|---|---|---|
| When a claim is broken off after the delivery limit: is every task then `expired`, or only one for which no work was permitted? | Only the latter. The other stays `uncertain` by the interruption, its delivery `interrupted` | L20 | 36, 73, 101 |
| Are two changes in one second both recorded? | Yes, in their order, also if the session has ended too | L20, C7 | 65, 93, 102 |
| When does an uncertain question end that nobody was given? | At its delivery limit | L15, L20 | 60, 78, 100 |
| What does a retry do to an `interrupted` delivery? | It is waiting again, and can then expire | [states](#four-events) | 87, 98, 103 |
| `not_begun: false` on other kinds, and what "never begun" covers after a retry | The same as no field. All attempts | L21 | 99 |
| Is the requester told of a late `cancel` that nobody could get? | No | [who is told](#who-is-told) | 83 |
| Is the most the whole time or only what is unknown? | The whole time | C2, L6 | 69, 96 |
| Two restarts without a retry between them | What is unknown is added up | C5 | 96, 97 |

The next text, `0f7677f`, was reviewed in a new conversation that held nothing of the earlier ones. **It does not count as the review that is needed either**, for two reasons that lie in how it was prepared:

- **The cases had lost facts.** They were given without their titles, and some titles held a fact that the row did not repeat, so two different cases could look the same. The reviewer also did not notice the one fact that had been left out on purpose.
- **The reviewer compared its own answers with the expected ones**, in free text, and called several of them equal although a time or a state was different.

No rule and no expected result changed. Each row now stands by itself, what is unknown after several restarts is [written as a calculation](#one-clock), and it says which text counts where this one and `em/0.2` differ. In the next review a program compares the answers, field by field.

## What would change

| In `em/0.2` | Would become |
|---|---|
| [The life of a request needs the clock](../specs/12-broker.md#time): until it has run, a late answer still counts | Checked at each step (L1) |
| A `task` with `expires_in_s` that was given out ends as `expired` | It becomes `uncertain` if the work may have begun (L14, L20) |
| The clock [first ends sessions, then requests](../specs/12-broker.md#time) | First what limits have done, then the sessions (L17, C7) |
| A confirmation [counts until somebody else claims](../specs/12-broker.md#time) | Once limit and lease are over, it does not (L7) |
| What was not confirmed [is queued again](../specs/12-broker.md#sessions) when its session ends | If the request becomes `uncertain`, it is `interrupted` (L19) |
| A receiver sees each request it owes in `requests.list`, with its text | Not the text of what it was never shown in time (L5) |
| The person can retry whatever is with them | Not once a limit has passed (L4) |
| [Which of several equal `accept`s](../specs/12-broker.md#left-to-each-broker) around a retry is the repeat is left to each broker | Only the latest one can have time left (L12) |
| `failed` says that the agent tried and could not | It can also say that it never began (L21) |
| A `task` whose confirmation was lost [is handed over again](../specs/11-guarantees.md#interruption) | Only within its delivery limit; then `uncertain` |
| The receiver of a request [is not told](../specs/12-broker.md#notices) that it expired | Told, if it was handed over |
| An `accept` [counts](../specs/12-broker.md#send) also if the delivery was not confirmed | Refused until it is (L16) |
| Notices to a sender of an `inform`, an answer or a `cancel`: none about time | Told if it was not delivered in time |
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
| 1 | What is a task past its resolution limit? | `uncertain` if its work may have begun, otherwise `expired` (L14, L15, L20) | A new final state. Then a late outcome has nowhere to go |
| 2 | May an answer have a delivery limit? | Yes. Some answers are only true for a while. Both sides are told if it expires | No, answers wait for ever |
| 3 | Is `accept` required when there is a start limit? | Yes, always (L9). Otherwise the broker cannot tell a late start from an early one | Count the delivery as the start |
| 4 | Must every overdue task go to a person? | Yes, if its work may have begun and its outcome is still missing. A late outcome is still accepted and settles it. Whoever wants fewer sets no resolution limit | Let a requester close its own overdue task: `cancel` already does this |
| 6 | What happens in doubt after a restart of the computer? | What the doubt affects waits until the person confirms it (C5). Work that was already accepted is not affected by doubt; the end of its session still interrupts it (C7). If the person is asked too often, the operator names a most | Take the most that can have passed: nothing is late, but good requests end. Or the least: nothing is lost, but old work can begin |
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
| A review of the whole, first without the expected results of the cases, by an outside engineer or an AI model of another family, who has not seen a program for it, nor an earlier review or its results. The answers are compared field by field by a program, not by the reviewer | Done for the text that is frozen |
| Its findings | Each one is settled. If a rule was broken, it is corrected, becomes a case, and is reviewed by itself. The whole is reviewed again only if a rule changed |
| Questions 1 to 4, 6 and 9 | Decided and written down |

### 2. The rules become part of the protocol

This needs a new version, and a decision of its own by the maintainer.

| Criterion | Target |
|---|---|
| The text | Frozen, and unchanged since the measurements below. What a change touches is measured again |
| Cases for one broker, 1 to 19, 21 to 24, 29 and 31 to 103 | All pass, in two brokers written apart |
| Each rule L1 to L21 and C1 to C8 that a broker or an adapter can break, deliberately broken | Always noticed by a case. Which break belongs to which rule is written down |
| Random sequences: the same ones for both brokers, each with and without somebody who looks (L17) | At least 10,000. Every disagreement is recorded and explained, and none is left open |
| What a receiver can see (L5), in the same sequences, answers included | Nothing after the limit, unless the broker accepted a confirmation for that receiver, of this attempt or an earlier one |
| The cases that need real programs | Pass with a clock that the test sets |
| Live agents that must not begin: after the limit, or without permission | At least 20 trials for each situation and each agent. **None begins** |
| The same agents with a valid permission | They begin. Otherwise the row above shows nothing |

Twenty trials without a wrong start do not show that it cannot happen: up to about one in seven would still fit. All results are published, also bad ones.

Deleting, and several brokers, are not part of either step. Their cases, 20, 25 to 28 and 30, stay open and are not counted as passed.

## If it is accepted

After the second step, as for [every change](../specs/15-versioning.md#how-the-protocol-changes): the pages, then the requirements and traces, then the brokers. The parts about several brokers and retention wait until those are designed. The first part can go alone.
