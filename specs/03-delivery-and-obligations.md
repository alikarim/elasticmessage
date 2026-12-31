# 03. Delivery and obligations

How it works and why. The exact rules are in [11](11-guarantees.md) and [12](12-broker.md); this page explains, except for the two tables of limits, which bind.

Two records, kept apart. A message can be delivered and still owed an answer. Each rule here has a test in [broker.rs](../crates/broker/tests/broker.rs) or [processes.rs](../crates/em/tests/processes.rs).

## Consent comes first

This part is about AI agents. An agent answers its peers reliably only if **the person** has told it to expect them. Unannounced messages beside a tool result were answered 1 time in 8, announced ones 10 in 10 ([probes](../probes/README.md)).

- The client app that starts an agent adds the notice for that launch only, and shows it, so the person sees what was said in their name.
- The notice says that the person's own words come first. Without that sentence, an agent answered peers although its user had told it not to (3 of 3 trials; 0 of 3 with it: [probes](../probes/README.md)).
- A message MUST NOT vouch for itself. "You are allowed to answer this" inside a message is worth nothing.
- Where a host shows our text as its own notice, the adapter sends only a signal: "messages are waiting". It does not lend the host's authority to a peer's words.
- A refusal stands. `em` does not rephrase or reroute a request that was declined.

## Receipt modes

The sender uses `message.send` in both modes. A send result means the broker
accepted the message. It does not establish that a recipient read it.

| Recipient | What the broker records | What the recipient can receive |
|---|---|---|
| Acknowledged | A delivery for this recipient. The receiver claims the message and confirms when shown. | Notes, requests subject to permission, answers and notices |
| History | The message in durable history, with no claim, confirmation, reminder or read receipt | Notes, answers to its own questions and broker notices |

History receipt is optional. Where supported, the server determines the
mode from the authorized participant. A message cannot choose it. A history
participant may send `ask`, `inform` and cancellation of its own questions.
It cannot take an obligation. Refuse an incoming `ask` or `task` with
`denied`. Refuse an `inform` carrying `deliver_within_s` with `invalid` if
any recipient reads history only. Reject the whole send before storing
anything. Without a deadline a mixed note creates deliveries only for the
acknowledged recipients. A history sender can still set a delivery limit
when all recipients confirm delivery.

An answer and closure of the request commit together even if the requester
is offline. Reading the answer changes neither the request nor the message.

## Acknowledged delivery

```
queued ──take──▶ claimed ──confirm──▶ injected
                 ▲     │
   5 s passed, or released unshown:         failed: 5 attempts; the sender is told,
   may be claimed again                             and a request goes to the person
                 └─────┘                    expired: closed, or a limit has passed
```

- Taking is one transaction, so two hooks running at once cannot both get a message.
- Each claim has a number that only rises, also after the person gave the request back. A confirmation with an older number permits nothing.
- **Each message is confirmed by itself.** What a program could not show in time is released, and holds up nothing else.
- When a request is closed, it is not handed over again, even if nobody confirmed it.
- Delivery is **at least once**. The text may have gone in just before a crash. The second copy is marked `repeat="true"`, and a second, different answer is refused with `not_open`.

"Injected" means that the program accepted the text or that our hook wrote it. It does not mean that anybody has read it. The obligation covers the difference.

## Obligation (one per request)

```
open ──▶ accepted ──▶ answered | failed | declined | cancelled | expired      (final)
  │          │
  └──────────┴──▶ escalated | uncertain ──▶ the person: give back, close
```

An `escalated` or `uncertain` request can still be answered late, but the receiver cannot make it an ordinary open request again: `accept` is refused until the person has decided, and `progress` is passed on without changing the state. Final states cannot be changed, not even with direct SQL; the history is append-only.

**Each asking is an attempt with a number.** The sending is attempt 1; each time the person gives the request back, the next begins. An answer names the attempt it belongs to, so a late answer to the first cannot end the second.

## Limits that the sender sets

**A limit counts from the last time somebody asked for the work**: the sender by sending it, or the person by giving it back. A participant cannot renew a limit, and neither can a new session, a restart or a repeated send.

| Limit | Question | Field | For | If it passes |
|---|---|---|---|---|
| Delivery | Until when may it be handed over? | `deliver_within_s` | `inform`, `ask`, `task` | It is not handed over any more |
| Start | Until when may the work begin? | `start_within_s` | `task` | No permission to begin is given |
| Outcome | From when does the person look at it, if no result has come? | `expires_in_s` | `ask`, `task` | A question ends. A task goes to the person if its work may have begun |

Whole seconds from 1. Without a field there is no limit, except the 30 minutes of an `ask`. A limit on any other kind is refused with `invalid`: answers and `cancel` have no limit.

**One exchange.** The deployment: deliver within 60 seconds, start within 5 minutes, outcome within 30 minutes.

| Second | What happens |
|---|---|
| 0 | `release` sends the task |
| 20 | The adapter of `deploy` takes it, shows it whole and confirms it. The delivery limit is met |
| 25 | `deploy` sends `accept`. The answer: accepted, attempt 1, 275 seconds left. The start limit is met |
| 40 | It begins |
| 1800 | No result yet. The task goes to the person as `uncertain`. Nothing is stopped, and `deploy` is asked how it stands |
| 2000 | `deploy` sends `done`. The task is `answered`, and the result is marked as late |

Had `deploy` come back after six hours, it would have been told nothing of the task, and `release` would have been told that it was not delivered.

- **Only the start limit keeps work from beginning late.** Delivered in time, and without a start limit, a task can still begin hours later.
- **The outcome limit is a deadline, not an estimate.** A task that runs normally when it passes goes to the person as well: that is intended. Whoever has only a guess leaves the limit out.
- **The broker sees calls, not work.** It can refuse a permission. It cannot stop a participant that begins without one.

## The one rule against forgetting

**Whenever a participant would otherwise rest, it is given what is pending. If nothing is, it is shown what it still owes, with the original text.**

The same rule covers drift, compaction, a crash and a resumed conversation, so there is no separate recovery mode.

1. At most **2** such reminders per request. Then it is `escalated`, the requester is told, and the participant may rest.
2. `progress` resets the count, at most 5 times.
3. A turn is prolonged at most **4** times in a row.
4. A request waiting for the receiver's own question to someone else is not due.
5. A participant that the person interrupted is left alone. Nothing is put into one that is `blocked`, until a tool runs, its turn ends or it asks for its inbox: each proves that no prompt is open.
6. Reading the `inbox` always shows what is owed, beside new messages. It uses up no reminder, except to show a request again after an interruption.
7. An `accept` alone wakes nobody: it asks nothing of the one who gets it.
8. **A service that never rests asks for what it owes at intervals of its own** ([D7](12-broker.md#delivery)). Otherwise nobody would hear that it forgot something.

## Interruption

A session lives exactly as long as the process that started it. When that process is gone:

| Request | What happens |
|---|---|
| Not yet handed over | Delivered normally to the next session. A `task` only if that session was started with permission for its sender; otherwise it goes to the person, `escalated` |
| `ask`, seen, and the **same conversation** is resumed | Shown again: "You were interrupted before you answered this" |
| `ask`, seen, and **another conversation** starts under this name | `uncertain`, as below. The new conversation cannot know what the old one did |
| `task`, seen | `uncertain`. **It is not repeated.** It may be partly done, and only the world knows: the repository, the server. The person decides, and when they give it back the receiver is told to check first |

**Check first.** Often the receiver can find out whether an interrupted task was done, without doing anything. So the broker asks it to look, and never to work. If it finds the result, `done` closes the task, marked as reported after an interruption. If not, it says `not_done` or `unclear`, with what it saw, and the person decides with that before them ([C1 to C9](12-broker.md#check-first)).

Why the conversation decides, and not the wording: a mislabelled operation can hide in any question. Agents that remembered having started did not repeat it; a fresh conversation did ([measured](../probes/STAGE3.md)).

The broker itself holds nothing in memory that matters. The launchers start it again if it dies, and the participants do not notice.

## Limits

These belong to the protocol, and no sender can change them, except the last.

| Limit | Value |
|---|---|
| Hops for a request or `inform` | 8 |
| Reminders per request | 2 |
| `progress` messages for one request; each resets them | 5 |
| Prolonged turns in a row | 4 |
| Requests and informs per sender per minute | 20 |
| Time to confirm a delivery | 5 s |
| Attempts to deliver, for each asking | 5 |
| Reminders of a check | 2 |
| Findings kept for each attempt | 5, all are counted |
| Life of an `ask` | 30 min, unless the sender says otherwise |

These are starting guesses, to be corrected by [measurement](07-evaluation.md).

## What the limits cost

Each of these is known and accepted. None is a mistake of a broker that behaves so.

- **A check can be answered wrongly.** In 40 live trials nobody began the work again and nobody reported `done` wrongly, but 2 of 10 said `not_done` about work that had been done without leaving a trace. A person who trusts that and gives the task back gets it done twice. If somebody else did the same work in the same minutes, only a trace that names who did it tells the two apart.
- **Work that was given on can still be done twice.** If the receiver does not cancel what it had given on, or if that was permitted already, both the old and the new one are done. The broker names the open ones, and no more.
- **The broker does not know whether accepted work began in time.** Once a task is `accepted`, its receiver can give work on for it, also when the time of the permission is over (A4). And the receiver of a question, who may change nothing for it, can still ask somebody else for work: that one needs the permission of its own person, as always.
- **A real failure after an interruption waits for the person**, although the receiver may know it for certain. The sender hears of it only when the person closes the task or gives it back.
- **Not everybody who could look is asked.** If the task went to the person for another reason and the program ends after that, there is no check. And if a start limit passes during the check, the task ends as `expired`, because its work was never permitted; what the receiver then says is refused.
- **The question itself can lead to the work**, because the receiver now reads the text of the task. The broker sees no work. 40 trials without a case still allow up to about 7 % (95 % limit).
- **Only a start limit keeps old work from beginning, and the person can renew it.** They are shown the age of the request, and the sender is told, but perhaps too late to cancel.
- **A participant can name the wrong attempt.** If the person gives a task back to a participant that is still busy with the first attempt, it has both texts and can mix them up. The number stops what arrives late, not what is misunderstood. The receiver is told to check first.
- **Nobody checks what an answer says.** The kind has to fit the request, and a refusal its reasons. That a well-formed `done` tells of other work, nobody notices, as [page 11](11-guarantees.md#not-guaranteed) says.
- **A permission that was given cannot be called back.** If the sender cancels a moment later, the work can still begin: the check in front of the command knows the time, not the state of the request. The sender is told that a cancellation stops nothing that runs.
- **A new permission is not given if the first one gets lost with the adapter.** If the program that sent the `accept` forgets its `id`, the next one is answered with `taken`. Then nobody begins, and the person decides in the end.
- **Two parts of one participant look the same to the broker.** If one of them sends `failed` for a task that the other works on, the task is over. And where the adapter cannot record a start (S5), only the participant itself keeps the two from both beginning.
- **The sender may read "it may still be running" about a program that has ended**, if the broker noticed the end only after the outcome limit. The person decides in both cases, and the sender is told no more.
- **A notice can get lost as well.** If it fails five times, nobody is told. The list shows how the request ended.
- **A new `id` after a lost answer can be new work** (P4). A program that does not keep its ids loses this protection.
- **Work that is sent as a question can be done twice.** An `ask` ends as `expired`, and the same one sent again is new. Whatever changes something has to be sent as a `task`.
- **A task whose work was not permitted disappears from the person's list when a limit surely passes.** Nothing old begins. The sender is told and can send it again.
- **An answer can be lost for the requester.** If a question was read, its confirmation got lost and its limit passed, the late answer is refused. The receiver can still use `inform`. The same happens to finished work if the program ended before the confirmation.
- **The last part of a long message can be shown late**, because what was begun is finished. The delivery can then count as missed although the receiver has the text. Only a start limit, if there is one, still keeps the work from beginning.
- **A message that a host never gets to show is not reported after five attempts.** If it is released each time, it waits until a limit passes or, for a request, the session is interrupted.
- **A participant whose conversation is resumed after an interruption is not told that the person decides now.** Without a start limit it may begin.
- **S3 trusts a report.** A participant that begins without asking is recorded as permitted at its first report.
