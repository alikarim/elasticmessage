# 11. Guarantees

What a broker does at each call is in [12](12-broker.md). What a broker promises, whatever it is written in, whichever participants it serves and on whatever system. The words MUST and MUST NOT bind an implementation. The last column names the test here that fails when the rule is removed. Labels with one letter, such as S2, are rules of [12](12-broker.md).

**In one sentence:** Elastic Message keeps track of who still owes what, durably, until it is closed or a person has been given it. **It does not make an operation outside the broker happen exactly once.** No message system can: a push, a payment or a deletion may have happened just before the crash that hid it.

## Three levels of trust

| Level | Example | Holds because |
|---|---|---|
| **The broker** | An interrupted task waits for the person | The rules below, tested without a model |
| **The host and the system** | A participant cannot act as another | It stays inside the limits of its host or system ([04](04-security.md#what-this-does-not-stop)) |
| **The participant** | A question is answered without changing anything. Work begins only with a permission | It reads the rule and follows it. For an AI model this is measured, never promised |

## Terms

A **participant** is the named identity a service, tool, application or agent uses to send or receive messages. The same rules apply to any program using the same [receipt mode](03-delivery-and-obligations.md#receipt-modes).

| Word | For any participant | For an AI agent |
|---|---|---|
| **Program** | What runs | The host: the program that runs the agent |
| **Adapter** | The part that speaks to the broker. A service may do that itself | Hooks and tools that put a message into the agent's work |
| **Shown** | Given whole to the part that acts on it | Put into the text that the model works with |
| **Conversation** | What it still knows after a restart. A service that keeps its own record goes on with the same one. One that forgets everything begins a new one | What the host calls a conversation or session |
| **Person** | Whoever may decide what is stuck. How that is established is outside this document | The same |

- **Message:** has an `id`, a `kind`, a sender and receivers. It never changes.
- **Delivery:** one message for one receiver using acknowledged delivery. History recipients have a durable message and no delivery. It is handed over by a **claim**, which has a number and ends after 5 seconds.
- **Request:** an `ask` or `task`. Its one receiver, the **debtor**, owes an answer.
- **Attempt:** each asking for the same request, numbered from 1. The sending is the first, and each time the person gives it back is another (A1).
- **Limit:** a time that the sender sets for the delivery, the start or the outcome. It counts from the last asking, and nobody but the person can renew it.
- **Session:** the time during which one running program holds a name. One conversation can span several sessions.

## Delivery

| State | Event | Next state |
|---|---|---|
| `queued` | claim | `claimed`, with the next number |
| `claimed` | confirmed with this number by the session that claimed it | `injected` |
| `claimed` | released unshown | may be claimed again 5 seconds later; the attempt to deliver is not counted |
| `claimed` | the claim ends, or the session ends | may be claimed again |
| `claimed` | the claim ends after the last allowed attempt, and it would be claimed again | `failed`; the sender is told, and a live request becomes `escalated` |
| `queued`, `claimed` | the request is closed, or a limit passes | `expired` |
| any | the person gives the request back | `queued` |

The whole table, with the special cases: [12](12-broker.md#delivery).

| # | Rule | Test |
|---|---|---|
| DG1 | At any moment a delivery has at most one valid claim, also when several ask at once | `many_claims_at_one_moment_give_each_message_once` |
| DG2 | A claim number MUST NOT be used twice for one delivery, not even after the person gives the request back. Attempts to deliver are counted separately | `an_old_acknowledgement_stays_old_after_a_retry` |
| DG3 | A confirmation meets a limit, or ends the handing over, only with the newest number and from the session that claimed. Any other permits nothing: while the request is with the person, an earlier one can still show that the text was handed to the program (D6). The same one twice changes nothing the second time | the simulation |
| DG4 | What was not confirmed is handed over again, marked as a repeat. Delivery is **at least once** | `delivery_repeats_until_confirmed…` |
| DG5 | A closed request MUST NOT be handed over again, also when its confirmation was lost | `a_finished_request_is_not_offered_again…` |
| DG6 | Nothing is put into a session that is waiting for its user's permission. A participant that asks for its inbox is not waiting | `a_blocked_session_is_left_alone…` |
| DG7 | Several messages that are handed over together are confirmed or released one by one. One that comes too late holds up no other (D2) | `a_message_given_back_unshown_waits_a_little_and_loses_no_attempt` |
| DG8 | After its delivery limit a message MUST NOT be handed over (D1) | `each_message_says_until_when_it_may_be_shown` |

"Injected" says that the program took the text. It does not say that anybody read it.

## Requests

| State | Event | Next state |
|---|---|---|
| – | `ask`, `task` | `open` |
| `open` task | `accept`, or `progress` (S3) | `accepted` |
| `open`, `accepted` | the reminders are used up | `escalated` |
| `open`, `accepted` | interruption, see below | `uncertain` |
| `open` task | the debtor starts again without permission for this requester | `escalated` |
| `escalated`, `uncertain` | the person gives it back | `open`, the next attempt: delivered again, all limits, reminders and permissions from zero |
| any of these four | `reply` to an ask, `done` for a task | `answered` |
| any of these four | `failed`, `decline`, `cancel`, or the person closes it | `failed`, `declined`, `cancelled` |
| any of these four, an `ask` | any limit passes | `expired` |
| any of these four, a `task` whose work cannot have been permitted | any limit passes | `expired` |
| `open`, `accepted`, a `task` whose work may have begun | any limit passes | `uncertain`. With the person already, it stays as it is |

`answered`, `failed`, `declined`, `cancelled` and `expired` are final.

| # | Rule | Test |
|---|---|---|
| R1 | A request is closed at most once, and a final state never changes | the simulation; `history_and_closure_cannot_be_rewritten` |
| R2 | Only the debtor answers; only the requester cancels; only the person gives back and closes | `every_outcome_closes_and_only_the_right_agent_may_use_it` |
| R3 | A participant MUST NOT bring back what waits for the person. `accept` is refused then, and `progress` changes no state. Saying how it ended is allowed; after an interruption only `done` is (C4) | `an_agent_cannot_revive_what_waits_for_the_person` |
| R4 | An answer never opens a request | `every_outcome_closes…` |
| R5 | Sending the same message again, or the same request while it is open, creates nothing | `the_same_message_twice_is_one_message` |
| R6 | A message, its deliveries, its request and its first event are stored together or not at all, and before the sender is told so | `a_kill_in_the_middle_of_a_write_leaves_all_or_nothing` |
| R7 | A task MUST NOT be handed to a session that was started without permission for its requester, also if it was sent or given back before that session began | `a_task_that_waits_needs_the_permission_of_the_session_that_gets_it` |
| R8 | A task MUST NOT become `declined` once somebody accepted it or reported progress, until the person gives it back. What was begun and stopped is `failed` | `a_task_that_was_begun_is_not_declined` |
| R9 | An answer, and a decision of the person, count only for the attempt that they name (A2). A late one MUST NOT end a newer attempt | `the_same_progress_note_counts_again_and_a_retried_task_can_be_accepted_again` |
| R10 | **A permission to begin MUST NOT be given twice in one attempt, nor after the start limit** (S1, S2) | the simulation; [traces](../tests/behaviour/README.md) |
| R11 | A limit that passed stays passed, also if the call that found it is refused (T1) | `a_limit_stays_passed_when_the_call_that_found_it_is_refused` |
| R12 | If nobody knows how long the computer was off, no limit counts as met in time (T4) | [traces](../tests/behaviour/README.md) |

## Reminders and waiting

| # | Rule | Test |
|---|---|---|
| W1 | A session that would rest is shown what it owes, at most 2 times in a row per request. Restoring after an interruption counts as one | the simulation |
| W2 | `progress` starts that count again, at most 5 times | the simulation |
| W3 | While the debtor waits for its own question about the request, the request brings no reminder | `asking_back_pauses_reminders…` |
| W4 | A participant that waits still receives, and may answer, other requests. So a circle can resolve | `a_circle_resolves_when_the_first_agent_answers…` |
| W5 | When nobody answers any more, every open request is escalated or uncertain, or waits, link by link, for one that is. The chain of waiting has an end | the simulation; `a_circle_in_which_nobody_answers…` |
| W6 | A chain of requests has at most 8 hops after the first | `agents_that_only_ask_back_run_into_the_hop_limit` |
| W7 | An `accept` alone wakes nobody (D9) | `an_accept_takes_the_place_of_nothing_and_comes_along_if_there_is_room` |

**What a circle costs.** With 2, 3 or 5 silent participants that only ask, the person gets **one** decision, not one for each. All of these questions end when their time is over (30 minutes unless set otherwise), also the one that waits for the person. **Tasks have no limit unless their sender sets one: they wait until the person decides.** After each decision, the next link is shown again.

## Interruption

When a session ends and the request had been seen, or may have been:

IG1 and IG2 speak of sessions and conversations that end or change. Within one, DG4 applies: a task whose confirmation was lost is given again, marked as a repeat.

| Request | Same conversation returns | Another conversation returns |
|---|---|---|
| `ask`, confirmed | Given back, marked as interrupted | `uncertain` |
| `ask`, handed over but not confirmed | Delivered again, marked as a repeat (IG4) | `uncertain` |
| `task` | `uncertain` | `uncertain` |

- IG1. A task that may have begun MUST NOT be handed over again without the person (`an_interrupted_task_is_never_repeated_without_the_person`).
- IG2. A conversation MUST NOT inherit what another one may have begun (`a_request_seen_by_one_conversation_is_not_given_to_another…`). If the program names no conversation, it counts as another. This also holds when the conversation changes inside a running program (`a_conversation_changed_inside_a_session_does_not_inherit`).
- IG3. Whenever the person has given a request back, the text says that it may already be done, also if it was escalated and not interrupted (`every_retry_warns_that_it_may_be_done`).
- IG4. An ask whose text was never confirmed is delivered to the same conversation again as a repeat (DG4).
- IG5. After an interrupted task its receiver is asked whether the work was done. **That question permits no work** (C1, C2; `a_new_conversation_is_asked_to_look_and_its_result_closes_the_task`). What it finds, other than `done`, goes to the person and closes nothing (C4; `what_was_not_found_stays_with_the_person_who_sees_it`).

## Not guaranteed

| # | Gap | What it means |
|---|---|---|
| N1 | **Effects outside the broker** | An interrupted operation may have happened, wholly, partly or not. The person decides |
| N2 | **A compacted conversation** | It keeps its identity but may have lost what it did. The broker cannot see the difference. If it did the work, was compacted and did not answer, it is given the request again **without** the warning of IG3. This holds for tasks too, when no session ended (`a_compacted_conversation_counts_as_the_same_one` pins this). How often a model then repeats the work is unmeasured. The adapter's record of each start (S5) stops the second one, where the host allows such a record |
| N3 | **A question that changes something** | The receiver is told not to. 0 of 8 did, against 9 of 16 before the present wording ([STAGE3](../probes/STAGE3.md)). The broker cannot tell |
| N4 | **Right answers, and private ones** | The broker checks who answers, not what. Only a refusal is limited to fixed words |
| N5 | **Prompt delivery** | A participant that is busy or blocked gets the message later, or not at all if it has a delivery limit |
| N6 | **Loss of power** | Tested: the broker killed while writing. Not tested: a crash of the system |
| N7 | **That work stops** | A limit that passes, and a `cancel`, stop nothing that runs (P1). A permission that was given cannot be called back |
| N8 | **That work began in time** | The broker sees calls, not work. It can refuse a permission. It cannot stop a participant that begins without one, or late. Whether accepted work began, it does not know |
| N9 | **That a finding is right** | After an interruption the receiver says what it found. In 40 trials nobody reported `done` wrongly, but 2 of 10 said `not_done` about work that had left no trace. A person who gives that back gets it done twice |
| N10 | **Work that was given on** | If the receiver had given tasks on before a request was given back, both the old and the new can be done. The broker names the open ones (A6), and no more |

More about what the limits do not do: [what they cost](03-delivery-and-obligations.md#what-the-limits-cost).

## For another implementation

Start with [14](14-implementing.md). Read [02](02-protocol.md) (messages, methods, errors), [03](03-delivery-and-obligations.md) (how it works, limits) and [12](12-broker.md) with this. [Behaviour traces](../tests/behaviour/README.md) put the same questions to any broker and compare the answers. A second broker, written from these pages alone, was tested with them: [result](../probes/SECOND-BROKER.md).
