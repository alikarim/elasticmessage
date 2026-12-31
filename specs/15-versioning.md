# 15. Versions and compatibility

**Four things have their own number.** Only the first concerns other implementations.

| What | Number | Where |
|---|---|---|
| The protocol | `em/0.3` | On every message and every call |
| Our program | `0.3.0`, in `Cargo.toml` | Changes with every release. The first two numbers are those of the protocol it speaks |
| Our database | `user_version` | [Evolution](02-protocol.md#evolution). Of no concern to others |
| The traces and messages | Their date | A new one shows a rule that already held. It is not a new version |

## Today: `em/0.x`

**Two programs understand each other only if their versions are equal.** `em/0.2` and `em/0.3` differ in meaning, and guessing whether something opens a request is unsafe.

- A broker MUST refuse a call with another version with `invalid`, and its text MUST name the version it speaks. Nothing is stored.
- A gateway MUST refuse a message with another version.
- There is no negotiation. A program that speaks several versions tries the newest first.

## From `em/1.0`

| Change | Allowed in | An older program |
|---|---|---|
| A new optional field | Minor | Ignores it. Therefore the sender may not depend on it |
| A new method, error, refusal reason or limit | Minor | Refuses or does not know it. The error says so |
| A new kind or part type | Major | Refuses it |
| Another meaning, a removed field, a new duty | Major | Refuses every call |

- Programs of the same major version MUST understand each other.
- A broker MUST accept every minor version of its major, also a newer one.
- A field is marked as deprecated for at least one minor version before a major version removes it.

### When `em/1.0` comes

All of these hold. "Today" is 2026-12-27.

| # | Condition | Shown by | Today |
|---|---|---|---|
| 1 | Two brokers, developed independently | Both pass the whole suite of 4 | Partly: the second was [written from the pages alone](../probes/SECOND-BROKER.md), by the same kind of model as the first |
| 2 | Two adapters, developed independently | Each works with a broker its author did not write | No: both are ours |
| 3 | Long sessions are measured | The [evaluation](07-evaluation.md), with enough runs for its bars | No |
| 4 | **The conformance suite covers every rule** | A list with each MUST and MUST NOT of [the protocol](02-protocol.md), [the guarantees](11-guarantees.md) and [the broker page](12-broker.md), and the test that fails without it. A rule that no trace can show names another way to check it | [The list](../tests/coverage/REPORT.md) exists and is measured. Open: the rules listed there as not verified, and an automatic test of an adapter |
| 5 | **The security boundaries are written down and tested** | For each boundary: who enforces it (broker, system, host or model), the test, and what it does not stop. Somebody who did not write it has reviewed it | Partly: [Security](04-security.md) and [guarantees](11-guarantees.md#three-levels-of-trust), without an outside review |
| 6 | **Older programs keep working, tested** | Recorded calls and messages of an older minor version run against the newer broker, and newer ones against the older. The records stay in the repository and are not edited | Not needed while `0.x` refuses other versions. The suite must exist before `1.0`, or its first minor version is untested |
| 7 | Three months without a change of meaning | The list of changes below | Starts with the last such change |

**Wanted, not required:** one implementer outside this project. Nothing shows better that the pages can be understood.

## How the protocol changes

1. An issue describes the problem, with an exchange that goes wrong today.
2. The pages change first, then [the list of requirements](../tests/coverage/README.md) and the tests, then our broker. A rule counts only when a test fails without it.
3. The change is listed below.

Correcting a page so that it says what the vectors already demand is not a new version.

## Changes

| Version | Date | |
|---|---|---|
| `em/0.2` | 2026-12-21 | First version meant for others |
| `em/0.2`, corrected | 2026-12-26 | Two gaps are closed. A task that waits needs the permission of the session that gets it ([R7](11-guarantees.md#requests)), and a task that was begun is not declined ([R8](11-guarantees.md#requests)). No message or call has another form, and no recorded trace had another answer, so the version is the same |
| `em/0.3` | 2026-12-27 | A request says until when it may be delivered, begun and answered. Each asking is an attempt with a number. After an interruption the receiver is asked to look whether the work was done. [What changes](#from-em02-to-em03) |
| `em/0.3`, optional history receipt | 2026-12-30 | A participant may read replies and notes in history without a delivery loop. Both modes use `message.send`. [Receipt rules](03-delivery-and-obligations.md#receipt-modes) apply where supported. The [local pairing calls](client-participants.md) are a server extension. |

## From `em/0.2` to `em/0.3`

| In `em/0.2` | In `em/0.3` | Page |
|---|---|---|
| The clock first ends sessions, then requests | Limits first (T1) | 12 |
| Until the clock has run, a late answer still counts | Checked at each step (T1) | 12 |
| A `task` whose life is over ends as `expired` | `uncertain`, if its work may have begun. If it is with the person already, its state stays | 11, 12 |
| Reading, and a call that is refused, change nothing | The call itself changes nothing, but limits that are over act first, and that stays (T1) | 12 |
| A question about a request holds back its reminders also after a retry | Only in the attempt for which it was asked (A4) | 12 |
| A retry gives no longer life | All limits count anew (G2) | 12 |
| An answer counts also if the delivery was not confirmed | Refused until it is (D5) | 11, 12 |
| `progress` is refused while a task is with the person | Taken from the session that confirmed the text, as long as its conversation has not changed. The task stays with the person, but its work counts as begun (P2) | 03, 11, 12 |
| `progress` or `done` without `accept` | Counts as the `accept` too (S3) | 11 |
| A list shows a receiver every request with its text | Only what was confirmed to it once (D4) | 12, 13 |
| Several messages, one confirmation | Each by itself; `delivery.release` (D2) | 02, 11, 12, 14 |
| The receiver is not told that a request expired | Told, if it was handed over | 12 |
| A limit on another kind has no effect | Refused with `invalid` | 02, 12 |
| The same request with another `expires_in_s` is another request | It is the same (P4) | 02, 12 |
| An `accept` sent again with the same `id` is answered like the first | It is answered with what holds now, and with `0` if it permits nothing (S2) | 12 |
| A second `accept` with another `id` is a repeat if it says the same, and otherwise refused with `not_open`, while the task is `accepted` | Either is answered with `0`, and remembered (S2) | 12 |
| An answer, and a decision of the person, name only the request | They name the attempt too, from the second on (A2) | 02, 11 to 13 |
| The same request sent again leaves no trace of its new `id`. After a lost answer and the end of the request it is new work | The `id` is remembered (P4) | 02, 12 |
| Which of several equal `accept`s around a retry is the repeat is left to each broker | The one with the same `id` (S2) | 12 |
| Only the newest number confirms | While the request is with the person, also an earlier one, to report but not to begin (D6) | 03, 11 |
| A lease needs no clock | Its end can make a waiting limit act (D1) | 12 |
| The requester is not told of a retry | Told (G3) | 12 |
| A notice names only the request, and is never withdrawn | It names the attempt (A5). Some are withdrawn (G3, P2) | 12 |
| After an interruption the receiver of a task is not told | It is asked whether the work was done, without permission to do it (C1 to C9) | 11, 12 |
| `failed` and `decline` are taken from any session while a task is with the person | Not after an interruption (C4) | 11, 12 |
| `to` of an answer is ignored | Refused if it names anybody but the other side (A2) | 02, 12 |
| A `task` may be sent about any request, also one that is closed | Refused if its sender owed that request and it is closed or in another attempt (A4) | 12 |
| Any message wakes a session at rest | Not an `accept` alone (D9) | 12 |
| The text says what an item is | Fields say it too ([what an item is](02-protocol.md#what-an-item-is)) | 02, 14 |
| The [view counts](13-view.md) every live request as owed | Two numbers: live, and confirmed and still owed (D7) | 13 |
| `agents.list` | `participants.list` | 02, 13 |
| The receiver is not told when its request goes to the person | Told or asked, if a limit or a restart was the reason ([who is told](12-broker.md#who-is-told)) | 12 |

### A store of `em/0.2`

There is no conversion. What was open in the old store has other rules for limits, repeats and confirmations, and would have to be guessed at. `em/0.3` begins with a store of its own, and the change is a step that the person takes:

1. Nothing new is sent with the old version.
2. Every request there that is `open` or `accepted` is finished or cancelled, and every one that is `escalated` or `uncertain` is decided by the person.
3. What is still on its way there, answers, cancellations and notices too, is delivered. For what is not, the person looks at it and lets it go. They note which work outside may be unfinished. The old store must then show nothing that waits.
4. The old broker and all its participants are ended. Its store stays as it is, to be read. Nothing is sent from it by a program.
5. The new version starts, with new conversations: an old one still holds requests that nobody owes any more. What is still wanted is sent again, by somebody who decided that. An unfinished request never gets new limits by itself.
