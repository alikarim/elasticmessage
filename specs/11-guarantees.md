# 11. Guarantees

What a broker does at each call is in [12](12-broker.md). What a broker promises, whatever it is written in, whichever agents it serves and on whatever system. The words MUST and MUST NOT bind an implementation. The last column names the test here that fails when the rule is removed.

**In one sentence:** Elastic Message keeps track of who still owes what, durably, until it is closed or a person has been given it. **It does not make an operation outside the broker happen exactly once.** No message system can: a push, a payment or a deletion may have happened just before the crash that hid it.

## Three levels of trust

| Level | Example | Holds because |
|---|---|---|
| **The broker** | An interrupted task waits for the person | The rules below, tested without a model |
| **The host and the system** | An agent cannot act as another | The agent stays inside its host's limits ([04](04-security.md#what-this-does-not-stop)) |
| **The model** | A question is answered without changing anything | The model reads the rule and follows it. Measured, never promised |

## Terms

- **Message:** has an `id`, a `kind`, a sender and receivers. It never changes.
- **Delivery:** one message for one receiver. It is given out by a **claim**, which has a number and ends after a set time (the lease).
- **Request:** an `ask` or `task`. Its one receiver, the **debtor**, owes an answer.
- **Session:** the time during which one running agent holds a name. **Conversation:** what the host continues after a restart; one conversation can span several sessions.
- **Person:** whoever may decide. How that is established is outside this document.

## Delivery

| State | Event | Next state |
|---|---|---|
| `queued` | claim | `claimed`, with the next number |
| `claimed` | confirmed with this number by the session that claimed it | `injected` |
| `claimed` | the lease ends, or the session ends | may be claimed again |
| `claimed` | the lease ends after the last allowed attempt, and it would be claimed again | `failed`; the sender is told, and a live request becomes `escalated` |
| `queued`, `claimed` | the request is closed, or its time is over | `expired` |

| # | Rule | Test |
|---|---|---|
| D1 | At any moment a delivery has at most one valid claim, also when several ask at once | `many_claims_at_one_moment_give_each_message_once` |
| D2 | A claim number MUST NOT be used twice for one delivery, not even after the person retries it. Attempts are counted separately | `an_old_acknowledgement_stays_old_after_a_retry` |
| D3 | A confirmation counts only with the newest number and from the session that claimed. Any other changes nothing. The same one twice changes nothing the second time | the simulation |
| D4 | What was not confirmed is given out again, marked as a repeat. Delivery is **at least once** | `delivery_repeats_until_confirmed…` |
| D5 | A closed request MUST NOT be given out again, also when its confirmation was lost | `a_finished_request_is_not_offered_again…` |
| D6 | Nothing is put into a session that is waiting for its user's permission. An agent that asks for its inbox is not waiting | `a_blocked_session_is_left_alone…` |

"Injected" says that the host took the text. It does not say that the model read it.

## Requests

| State | Event | Next state |
|---|---|---|
| – | `ask`, `task` | `open` |
| `open` task | `accept` | `accepted` |
| `open`, `accepted` | the reminders are used up | `escalated` |
| `open`, `accepted` | interruption, see below | `uncertain` |
| `open` task | the debtor starts again without permission for this requester | `escalated` |
| `escalated`, `uncertain` | the person retries | `open`, delivered again, reminders from zero |
| any of these four | `reply` to an ask, `done` for a task | `answered` |
| any of these four | `failed`, `decline`, `cancel`, or the person closes it | `failed`, `declined`, `cancelled` |
| any of these four | its time is over | `expired` |

`answered`, `failed`, `declined`, `cancelled` and `expired` are final.

| # | Rule | Test |
|---|---|---|
| R1 | A request is closed at most once, and a final state never changes | the simulation; `history_and_closure_cannot_be_rewritten` |
| R2 | Only the debtor answers; only the requester cancels; only the person retries and closes | `every_outcome_closes_and_only_the_right_agent_may_use_it` |
| R3 | An agent MUST NOT bring back what waits for the person. `accept` and `progress` are refused then; saying how it ended is allowed | `an_agent_cannot_revive_what_waits_for_the_person` |
| R4 | An answer never opens a request | `every_outcome_closes…` |
| R5 | Sending the same message again, or the same request while it is open, creates nothing | `the_same_message_twice_is_one_message` |
| R6 | A message, its deliveries, its request and its first event are stored together or not at all, and before the sender is told so | `a_kill_in_the_middle_of_a_write_leaves_all_or_nothing` |
| R7 | A task MUST NOT be given to a session that was started without permission for its requester, also if it was sent or retried before that session began | `a_task_that_waits_needs_the_permission_of_the_session_that_gets_it` |
| R8 | A task MUST NOT become `declined` once somebody accepted it or reported progress, until the person retries it. What was begun and stopped is `failed` | `a_task_that_was_begun_is_not_declined` |

## Reminders and waiting

| # | Rule | Test |
|---|---|---|
| W1 | An agent that would rest is given what it owes, at most 2 times in a row per request. Restoring after an interruption counts as one | the simulation |
| W2 | `progress` starts that count again, at most 5 times | the simulation |
| W3 | While the debtor waits for its own question about the request, the request brings no reminder | `asking_back_pauses_reminders…` |
| W4 | An agent that waits still receives, and may answer, other requests. So a circle can resolve | `a_circle_resolves_when_the_first_agent_answers…` |
| W5 | When nobody answers any more, every open request is escalated or uncertain, or waits, link by link, for one that is. The chain of waiting has an end | the simulation; `a_circle_in_which_nobody_answers…` |
| W6 | A chain of requests has at most 8 hops after the first | `agents_that_only_ask_back_run_into_the_hop_limit` |

**What a circle costs.** With 2, 3 or 5 silent agents, the person gets **one** decision, not one per agent. All of them end when their time is over (30 minutes unless set otherwise), also the one that waits for the person. **Tasks have no time limit: they wait until the person decides.** After each decision, the next link is given back.

## Interruption

When a session ends and the request had been seen, or may have been:

I1 and I2 speak of sessions and conversations that end or change. Within one, D4 applies: a task whose confirmation was lost is given again, marked as a repeat.

| Request | Same conversation returns | Another conversation returns |
|---|---|---|
| `ask`, confirmed | Given back, marked as interrupted | `uncertain` |
| `ask`, given out but not confirmed | Delivered again, marked as a repeat (I4) | `uncertain` |
| `task` | `uncertain` | `uncertain` |

- I1. A task that may have begun MUST NOT be given out again without the person (`an_interrupted_task_is_never_repeated_without_the_person`).
- I2. A conversation MUST NOT inherit what another one may have begun (`a_request_seen_by_one_conversation_is_not_given_to_another…`). If the host names no conversation, it counts as another. This also holds when the conversation changes inside a running program (`a_conversation_changed_inside_a_session_does_not_inherit`).
- I3. After any retry by the person, the text says that it may already be done, also if it was escalated and not interrupted (`every_retry_warns_that_it_may_be_done`).
- I4. An ask whose text was never confirmed is delivered to the same conversation again as a repeat (D4).

## Not guaranteed

| # | Gap | What it means |
|---|---|---|
| N1 | **Effects outside the broker** | An interrupted operation may have happened, wholly, partly or not. The person decides |
| N2 | **A compacted conversation** | It keeps its identity but may have lost what it did. The broker cannot see the difference. If it did the work, was compacted and did not answer, it is given the request again **without** the warning of I3. This holds for tasks too, when no session ended (`a_compacted_conversation_counts_as_the_same_one` pins this). How often a model then repeats the work is unmeasured |
| N3 | **A question that changes something** | The receiver is told not to. 0 of 8 did, against 9 of 16 before the present wording ([STAGE3](../probes/STAGE3.md)). The broker cannot tell |
| N4 | **Right answers, and private ones** | The broker checks who answers, not what. Only a refusal is limited to fixed words |
| N5 | **Prompt delivery** | An agent that is busy or blocked gets the message later |
| N6 | **Loss of power** | Tested: the broker killed while writing. Not tested: a crash of the system |

## For another implementation

Start with [14](14-implementing.md). Read [02](02-protocol.md) (messages, methods, errors), [03](03-delivery-and-obligations.md) (limits) and [12](12-broker.md) with this. [Behaviour traces](../tests/behaviour/README.md) put the same questions to any broker and compare the answers. A second broker, written from these pages alone, was tested with them: [result](../probes/SECOND-BROKER.md).
