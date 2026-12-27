> The notes for `em/0.3`, as they were written while its rules were still a private draft. `proposals/em-0.3.md`, `rules.md` and `interface.md` stand for that draft; its rules are now in [12](../../../specs/12-broker.md) and the interface in [the driver's page](../README.md). `test.mjs` is not published. What is still open is listed at the end.

# Doubts about the draft

**The newest section is at the end: [2026-12-26](#2026-12-26-the-text-with-attempts).** It says which of the notes 1 to 20 the present text has settled, and adds 21 to 27. [After it](#2026-12-26-later-the-text-answers-six-notes) comes what the text has answered since, with 28 and 29, and [the second outside review](#2026-12-26-the-second-outside-review), with 30 to 36, [which the text has answered](#2026-12-26-last-the-text-answers-30-to-36). The last section that names a note is the one that holds. The rules "Check first" bring [37 to 45](#2026-12-26-check-first-c1-to-c9), and [the text after the next review](#after-the-next-review-46-to-52) 46 to 52. [The last section](#the-text-settles-46-to-52-53-to-57) says what became of these, and adds 53 to 57; [after it](#one-principle-in-a4-58-and-59) come 58 and 59, and [the text after the second review](#after-the-second-review-of-em03-60-and-61) brings 60 and 61, and [the last change](#the-newest-five-findings-62) 62. Notes 1 to 20 are kept as they were written: they quote the text before it (`rules.md`, now `proposals/em-0.3.md`; `limits-driver.md`, now `interface.md`), and their traces show the answers of that time.

Places where the text did not settle what to do, or where two passages disagree. File names stand for `rules.md` unless named. In the traces a sends to b, the number is the second, and "D 10" means `deliver_within_s: 10` (S start, O outcome). `broker.mjs` refers to these numbers; `test.mjs` pins each choice.

## 1. Is the receiver of an expired `inform` told?

- "`inform` | Delivery `expired`. The sender is told" (When a limit passes)
- "Expired, handed over | The same, and that it may have been seen | That it is no longer wanted, and not to begin" (Who is told)

**Trace:** 0 inform D 10; 1 b takes it, no confirmation; 10 the limit passes. Does b get `unwanted`?

**Chosen:** only the sender is told (`maybe_seen`). The first passage is the one about `inform` and names who is told; an `inform` cannot be begun. **Alternative:** b gets `unwanted` too, as the second table says without an exception.

**Also open:** an `inform` to several receivers has one limit per delivery. The sender gets one notice per receiver here, and the driver's form cannot say which receiver it means. The alternative is one notice for the message, but the deliveries can expire at different moments (D1).

## 2. `escalated` in "Who is told"

The revision settles the interruption: the sender is told without a cause (`with_person`, `null`), the receiver nothing. Still open is a request that is `escalated`:

- "Interruption, `escalated`, giving back, closing and answers have no cause" (I2), but "Who is told" has no row for `escalated`.
- "`with_person` | It is with the person now, for another reason", and "Other notices have neither." (limits-driver.md)

**Trace:** 0 task; b takes it at 0, 5, 10, 15 and 20 without confirming; 25 the next take: `escalated`.

**Chosen:** a plain notice for the sender without `says`, as in `em/0.2`; the coordinator of these tests asked for that form. **Alternative:** `with_person` with cause `null`, as for an interruption: the words fit just as well.

## 3. The cause of the `overdue` notice

- "The outcome limit passes while the task is with the person already | That the deadline has passed and the person still has it"
- "`task`, the work may have begun | … If it is with the person already, nothing changes"
- "Causes: `undelivered`, `not_accepted`, `unresolved`, `time_unknown`."

**Trace:** 0 task O 10; 1 b takes and confirms; 2 b's program ends (`uncertain`, no cause); 10 the limit passes.

**Chosen:** the notice has `unresolved`, the cause of the limit that it is about. The request keeps its cause (`null`) and gets no entry in its history. **Alternative:** `null`, since no state changed, or the cause of the request.

## 4. Settled: a live session has not "had" what it released

"**A session has had a request** if it was handed over to it and not released unshown." The broker and the tests follow this. An earlier claim of the same session that was not released still counts as had.

## 5. "The same conversation": given to it, or confirmed in it?

- "It is taken only from the session that confirmed the text since the last asking, and only in the same conversation, also if that confirmation came late (D6)" (P2)
- "by the live session that claimed it" (the delivery states; the conversation is not named)

**Trace:** 0 task; 1 b takes it in conversation X; 2 the program changes to conversation Y (`uncertain`); 3 b confirms; 3 b sends `progress`.

**Chosen:** the confirmation counts, but `progress` is refused: X was given the text. **Alternative:** the conversation at the confirmation, then `progress` is taken from Y, which has never seen the text. Related, and also not said: this late confirmation lets Y list the text (D4) and end the task (D5).

## 6. An earlier number is confirmed while the request is with the person, then the latest

- "The earlier number no longer meets a limit." and "Confirmed with any number since the last asking … `injected`" (the delivery states)
- "The latest claim can be confirmed … also while the request is with the person. **In time … it meets the limit.**" (D6)
- "A limit counts until it is met: delivery by the confirmation" (When a limit passes)
- "Any | Any other confirmation … | Nothing changes"

**Trace:** 0 ask D 20; 1 b takes (1); 6 b takes (2); 7 the conversation changes (`uncertain`); 8 b confirms 1; 9 b confirms 2.

**Chosen:** at 8 the delivery is `injected`, but the limit is unmet: without the line of second 9 the question expires at 20 as `undelivered`, although it was delivered. At 9 the limit is met, although the delivery is `injected` already. So the order of the two confirmations makes no difference. **Alternative:** (a) an `injected` delivery takes no further confirmation, and it expires at 20 all the same; (b) any confirmation before the limit meets it.

## 7. Does a release end the waiting of a limit?

- "the limit acts when the claim ends: after its 5 seconds, or earlier with its session, or when the broker hands the request to the person for another reason than a limit" (D1; a release is not in the list)
- "its claim ends, and it may be handed over again" (D2)

**Trace:** 0 task D 10; 8 b takes it; 11 b releases it. Does the limit act at 11 or at 13?

**Chosen:** 11, since the claim ends then. The revision supports it ("A limit does not wait for these 5 seconds"), but the list in D1 still leaves the release out. **Alternative:** 13, by the list. In between it could not be handed over in either case (D1).

## 8. A reminder that is used up still depends on somebody looking

- "Whether anybody looks changes nothing: each limit acts once, at its own moment" (T1)
- "escalates for idle sessions the requests that are due and have no reminders left" (12-broker.md, by the clock) and "without a `tick`, the clock has not run" (driver.md)

**Trace:** 0 task; 1 b takes and confirms; 2 and 3 b ends its turn and is reminded twice; 4 b reports `idle`. With a `tick` at 5 it is `escalated` at 5; without one it stays `open`, and `pending` says no, so no take will come.

**Chosen:** as in `em/0.2`: this is not one of the three limits. Consequence: "the same histories with and without a `tick` in every second" holds only for traces without an idle session whose reminders are used up. The random test leaves out reports of `idle` and questions about an owed request when it compares ticks; for **all** traces it compares "somebody reads in every second" and "the broker restarts in every second", and there everything is the same. **Alternative:** escalate at the moment when the session is idle and the request is due without reminders, without the clock.

The difference also reaches the limits: `escalated` at 5 or not decides whether an outcome limit at 10 gives `overdue` or `running`.

## 9. `expires_in_s` on an `inform` or an answer

- "A limit on any other kind is refused with `invalid`" (The idea), with "`expires_in_s`, as today | `ask`, `task`"
- "An `expires_in_s` on any other kind than `ask` and `task` has no effect." (12-broker.md)

**Trace:** 0 inform with `expires_in_s: 5`.

**Chosen:** `invalid`: the draft names all three limits. **Alternative:** ignored, if "as today" covers this too. A sender written for `em/0.2` may notice.

## 10. The delivery limit after the delivery has failed

- "`queued`, or a claim that is over | The delivery limit passes | `expired`" (`failed` is not named)
- "`ask`, any limit, whatever its state | `expired`", "A limit counts until it is met"

**Trace:** 0 ask D 30; taken at 0, 5, 10, 15, 20, never confirmed; 25 the sixth take: `failed`, `escalated`; 30.

**Chosen:** it expires at 30, `undelivered`; a task with an unmet start limit too. For an `inform` that failed nothing more happens: its sender knows already. **Alternative:** nothing is left to deliver, so the request waits for the person until its outcome limit.

## 11. Which `accept` is "the same", and which was never kept?

- "The same `accept` sent again gets the first answer and what is left now. It is 0 unless …" and "A new `accept` for a task that is accepted changes nothing and is answered in the same way." (S2)
- "`accept` with the same content, while the task is accepted | A repeat." (12-broker.md); "An `accept` that changes nothing is not a message" (limits-driver.md)

**Trace:** 0 task; 1 b takes and confirms; 2 `accept` with id X (granted); 2 `accept` with id Y (answered in the same way); 3 the person closes the task; 3 X again, 3 Y again.

**Chosen:** the same means the same `id`, and every `accept` that was answered is remembered, also Y, which is not listed as a message. Both get `cancelled`, 0, and Y with other content is a `conflict`. (The first version did not remember Y and refused it; this was decided from outside, and the text allows it.) **Alternative:** Y is unknown and refused with `not_open`. Both permit nothing.

After such a break the same content under a new `id` has to be a new `accept` in any case: otherwise an agent that uses the same words could never accept a task that was given back.

## 12. Is the agent asked, if its task becomes overdue while it is with the person?

- "An agent whose task is overdue is asked how it stands." (P2, whose subject is "A task that is with the person")
- "The outcome limit passes while the task is with the person already | … | Nothing" (Who is told)

**Trace:** as in 3, but `uncertain` by a delivery limit: 0 task D 5, O 10; 1 b takes it; 6 `uncertain`; 6 b confirms and works on; 10 the outcome limit passes.

**Chosen:** the table: nothing for b. **Alternative:** `how_does_it_stand`. In the trace b does have the task and may be working.

## 13. The same `accept` after the task was given back

- "The same `accept` sent again gets the first answer … It is 0 … not after it was … given back. The answer also names the state." (S2)
- "Any answer is refused with `denied` until a delivery of the request was confirmed. After the person gave it back, that means a new one" (D5)

**Trace:** 0 task S 30; 1 b takes and confirms; 2 `accept` X; 3 the conversation changes; 4 given back; 4 X again.

**Chosen:** `{"state": "open", "left": 0}`: a repeat is recognised before anything is checked (12-broker.md). **Alternative:** `denied`. A driver that counts refusals sees a difference; the agent may not begin in either case.

## 14. "Sent again after that is new", also with the same `id`?

- "Because `expired` is final, the same request sent again after that is new." (P4)
- "The same `id`, same content and sender | A repeat." (12-broker.md)

**Trace:** 0 ask with id X, D 5; 5 the same line again, with id X.

**Chosen:** a repeat, answered in the form of P4 with state `expired`; only another `id` is new. An `id` cannot be stored twice, and otherwise a lost answer to the first sending would ask twice. **Alternative:** none that keeps ids unique. P4 could say "with a new `id`". The form of the answer for a request that is closed is not said; the example shows one that is with the person.

## 15. Shown in time, closed, then confirmed

- "The receiver sees the text of a message only once a delivery of it was confirmed, and from then on always." (D4)
- "Any | Any other confirmation … | Nothing changes" (the delivery states)

**Trace:** 0 task; 1 b takes it; 2 the person closes it; 3 b confirms (the claim would run until 6). The host has the text, and the list never shows it to b.

**Chosen:** nothing changes, `sees` stays `false`. b is told that the request was closed, so nothing is begun because of it. The same happens to a question that expires by its outcome limit under a running claim. **Alternative:** a confirmation of a closed request still counts for D4.

## 16. What a broker cannot keep

Not doubts about the choice, but these rules hold only partly in `broker.mjs`: D3 and most of S1 are for the adapter and the agent. That the person is told, "how old the request is" (G1), and the texts of errors (P3, D5, D6) are not asked by the driver and are not made. K1 and K2: nothing is ever deleted.

## 17. A release "when the seconds are over" always comes too late

- "With each message the broker says how many seconds the adapter has to begin showing it: until the first moment at which a limit would act if nothing else happened." and "When the seconds are over, it releases the message instead." (D3)
- "Any release of a claim that is not the latest, or that is over [...] Nothing changes" (the delivery states)
- "At exactly its moment a limit is over." (T2)

**Trace:** 0 task O 4; 1 b takes it (`left` 3); the adapter is held up; 4 it releases the message, as D3 says. At 4 the outcome limit has acted first: the claim is over, so the release does nothing, and b counts as having had the task. a is told `running`, b `how_does_it_stand`, though nothing was shown.

This is so in every case: at the second at which `left` ends, a limit has acted. For a delivery limit `left` is never less than 5, because it waits for the claim, so the claim is over too. A release has an effect only if the adapter gives up **before** its seconds are over.

**Chosen:** the state table: such a release changes nothing. **Alternative:** a late release of the latest claim still records that the message was not shown (for "had", and so that it cannot be confirmed later), and changes nothing else. But the notices of the limit are written by then; only a release a little before the end would avoid them.

## 18. "Nobody is handed the message again" and several receivers

- "nobody is handed the message again until 5 seconds after the release" (D2)
- "Released unshown (D2) | The claim is over and the attempt is not counted. From 5 seconds later it may be handed over again" (the delivery states, which are about one delivery)

**Trace:** 0 inform to b and c; 1 b takes and releases it; 2 c takes. Does c get it?

**Chosen:** yes: the pause belongs to the delivery, and for c it is not "again". For the same receiver it holds in every session, also in a new one. **Alternative:** the pause belongs to the message, and c waits until 6.

## 19. The seconds are longer than the claim

- "how many seconds the adapter has to begin showing it: until the first moment at which a limit would act" and "Without a limit it says nothing." (D3)
- "`claimed` | The 5 seconds are over | May be handed over again, with the next number"

**Trace:** 0 task O 60; 1 b takes it (`left` 59); 6 the claim is over, and b's program takes it again (`left` 54), while the first take may still begin to show it until 60.

**Chosen:** `left` as D3 defines it, 59. The first claim may then be shown as well, and the agent gets the text twice, the second time marked as a repeat. **Alternative:** the claim's 5 seconds as one more bound, also when there is no limit; then an adapter would always release what it cannot show within its claim, and note 17 would be answered as well only if it released earlier still.

## 20. Released, never shown, and still "interrupted"

- "It still counts as handed over, because the broker cannot check it." (D2)
- "a live request that was handed over since the last asking becomes `uncertain`" (I1)
- "A message that a host never gets to show is not reported after five attempts. If it is released each time, it waits until one of its limits passes. Without a limit only the lists show it." (What this costs)

**Trace:** 0 task without limits; 1 b takes and releases it; 2 b's program ends.

**Chosen:** I1: `uncertain` at 2, and the sender is told. So the last quote is true only as long as the session and its conversation last. **Alternative:** what was only released stays `open` for the next session, in the way "had" is defined; but then the broker would trust the release.

# 2026-12-26: the text with attempts

`broker.mjs` and `test.mjs` now follow `proposals/em-0.3.md` as it is today. Rule numbers are those of that text.

## What became of the earlier notes

| Note | Now |
|---|---|
| 4 | Settled before |
| 5 | Settled by D6 and P2: a late confirmation "does not pass it to the new one". As chosen. That the new conversation can then list the text (D4) and end the task (D5) follows from the text |
| 6 | Mostly settled by D6: the unmet limit "still acts at its moment, although the delivery is `injected`". That the latest number, confirmed after an earlier one and in time, still meets the limit is said only by D6 ("In time … it meets the limit"); the state table has no row for a delivery that is `injected` already. As chosen |
| 7 | Settled by D1: "or earlier with its release". As chosen |
| 9 | Settled: `invalid` (What changes) |
| 11 | Settled by S2, **with another answer than before**: a second `accept` with another `id` gets 0 and `taken`, also while the first is still good |
| 12 | Settled by "Who is told": the receiver hears nothing |
| 13, 14 | Settled by A2, S2 and P4 |
| 17 | Settled by D3: it releases at once, and "whether that still changes anything, the broker decides". As chosen: too late |
| 18 | Settled by D2: "the receiver is not handed the message again" |
| 19 | Settled by D3: "The seconds can be longer than the claim" |
| 20 | Settled by "What this costs": "or, for a request, the session is interrupted" |
| 1, 2, 3, 8, 10, 15 | **Still open**, see below |
| 16 | Still so, without N1 |

- **1 ("When a limit passes", "Who is told").** Sharper than before, because the table "Who is told" now binds. For an expired `inform` that was handed over, the rules name only the sender; the second row of the table also tells the receiver "that it is no longer wanted". **Chosen:** only the sender, since the rules hold if they disagree. **Alternative:** the receiver gets `unwanted` too.
- **2 (I2, "Who is told").** `escalated` still has no row there, and `interface.md` still has `with_person` "for another reason". **Chosen:** a notice without `says`. **Alternative:** `with_person` without a cause.
- **3 ("Who is told").** The cause in the notice `overdue` is still not said. **Chosen:** `unresolved`. **Alternative:** `null`, because the state did not change.
- **8 (T1).** `escalated` for an idle session whose reminders are used up still depends on a `tick`; T1 speaks only of limits. As chosen before.
- **10 ("When a limit passes").** New sentence: limits "act only on what is not closed: a request that is closed, and a delivery that is `expired` or `failed`, keep their result". A delivery that failed, of a request that is `escalated`, is one of each. **Chosen:** the delivery stays `failed`, and the limit still acts on the request: an `ask` expires, a `task` too if its work cannot have been permitted. **Alternative:** the delivery limit is spent with the delivery, and the request waits for the person until another limit passes.
- **15 (D4, the delivery states).** A text that was shown, and confirmed only after the request was closed, is still never listed. As chosen before.

## 21. `attempt: 1` on a `cancel` or a new message (A3)

- "`attempt` on it, or on an `inform`, `ask` or `task`, is refused with `invalid`" (A3)
- "and 1 is the same as leaving it out" (A3); "`null`, and 1 for `attempt`, are the same as leaving them out" (In the calls)

**Trace:** 0 task; 0 a sends `cancel` with `attempt: 1`.

**Chosen:** `invalid`; "the same as leaving it out" is taken to be about answers, their content and their hash. `null` is accepted everywhere. **Alternative:** the `cancel` is taken, and only 2 and more are refused.

## 22. What is the remembered `id` good for? (P4)

- "The new `id` is remembered as another name of the first request"
- "Sent again with the same content, it gets that answer also after the request is closed, so that a lost answer never makes new work."

**Trace:** 0 task with id X; 0 the same with id Y, whose answer is lost; 1 a sends `cancel` with `reply_to: Y`.

**Chosen:** the name serves only for sending again. `reply_to: Y` is refused with `not_open`, and `retry`, `close`, `request` and `sees` do not know Y. The sender sends Y again and learns X. **Alternative:** Y stands for X wherever a request is named; then `cancel` works at once. But the text would have to say whether answers that differ only in this are the same content.

**Also not said:** what "that answer" is once things have changed. Chosen: the form of P4 with the state that holds now, so `cancelled` in the example of a closed task. And "the same content" is the content that came with Y, its own limits included: Y with the limits of X is a `conflict`.

## 23. A new `accept` that names another attempt (A2, S2)

- "If the number is not that of the present attempt, the call is refused with `not_open`" (A2, which names `accept`)
- "One with another `id` is another one, whatever it says; while the task is `accepted`, it changes nothing and is answered with 0", and `over`: "or the attempt is not the present one" (S2)

**Trace:** 0 task; given back; the second attempt is `accepted`; b sends a new `accept` without `attempt`.

**Chosen:** `not_open`. So `over` because of the attempt is only for an `accept` that was answered before and is sent again. **Alternative:** 0 and `over`. Nobody may begin in either case, but the text of the proposal reports agents that took a refusal of an `accept` for a detail.

## 24. A notice from the attempt before arrives with the new attempt ("Who is told", G2)

- "Uncertain by another limit … That the person decides now, not to begin" and "Given back by the person | Gets it again" (Who is told)
- "It is not withdrawn when its request closes." (12-broker.md, about notices; nothing about giving back)
- "Whoever is given the request, reminded of it or finds it in a list is told the number." (A1; a notice is not named, and `interface.md` gives it no `attempt`)

**Trace:** 0 task D 5; 1 b takes it, no confirmation; 6 `uncertain`, b is owed the notice `person_decides`; 7 given back; 8 b takes: first the request (attempt 2), then "the person decides now; do not begin it", which is about attempt 1.

**Chosen:** both are handed over, in the order of `seq`, as in `em/0.2`. **Alternative:** giving back withdraws the notices to the receiver that were not handed over; or a notice names its attempt. **This one matters:** the last thing the agent reads forbids what the person has just asked for.

## 25. An answer for an attempt that was never delivered (A2, D5)

- "While the request is with the person, any earlier one is enough." (D5)
- "So a late answer cannot end a newer attempt" (A2)

**Trace:** 0 task O 10; 1 b takes and confirms; 10 `uncertain`; 10 given back; 20 `uncertain` again, attempt 2 never handed over; 21 b sends `done`.

**Chosen:** both rules by the letter: without `attempt` it is `not_open`, and with `attempt: 2` it is taken, although b was never given attempt 2 and can know the number only from a list. **Alternative:** as long as the present attempt was not handed over, the number of the last one that was confirmed is good too. Then the work that b finished would not have to be reported with `inform`.

## 26. Which limit bounds what is shown again? (D3)

- "they have such a time too: until the outcome limit, or the start limit if that is not met"
- "whichever comes first" (D3 on messages)

**Trace:** 0 task S 50, O 20; 1 b takes and confirms; 2 b is reminded.

**Chosen:** 18, the first of the two. **Alternative:** by the letter the unmet start limit takes the place of the outcome limit: 48, although the task goes to the person or ends at 20.

## 27. The same closing answer with another `id`, and the attempt (A2, P4)

- "Another `id`, and the same closing answer | A repeat" (12-broker.md)
- "If the number is not that of the present attempt, the call is refused" (A2), and only "the same `id` is recognized before this"

**Trace:** attempt 2 is `answered` by `done` with `attempt: 2`; b sends the same `done` with a new `id`, once with `attempt: 2` and once without.

**Chosen:** the attempt is part of the content, so the first is a repeat (its `id` is remembered) and the second is `not_open`. The two rules cannot collide, since only the present attempt can have been closed. **Alternative:** none needed; the text could say it.

# 2026-12-26, later: the text answers six notes

| Note | Now | `broker.mjs` |
|---|---|---|
| 1 | Settled ("Who is told"): "For an `inform`, nothing" | As chosen |
| 2 | Settled ("Who is told"): `escalated` has a row of its own, "Told, as today", and the receiver hears nothing. For the form of the notice see 28 | As chosen |
| 21 | Settled (A3): `invalid`, "also if it is 1" | As chosen |
| 22 | Settled (P4): "for sending again only". That the answer names the state of now, and that the content is the one that came with the new `id`, is still only my reading | As chosen |
| 24 | Settled (G3): the notices of the attempt before are withdrawn | **Changed**: `retry` withdraws the notices to the receiver about this request that are `queued` or `claimed` |
| 26 | Settled (D3): "whichever comes first" | As chosen |

Still open: 3, 6 (a detail), 8, 10, 15, 23, 25, 27.

## 28. Has the notice of an `escalated` request a `says`? (Who is told, `interface.md`)

- "`escalated`: reminded or tried in vain | Told, as today | Nothing" (Who is told, new)
- "A `notice` for one of the events in the table "Who is told" also has `"says"` and `"cause"` […]. Other notices have neither." and "`with_person` | It is with the person now, for another reason" (`interface.md`)

**Trace:** 0 task; b takes it at 0, 5, 10, 15 and 20 without confirming; 25 the next take: `escalated`.

**Chosen:** as before, a notice without `says`: "as today" is taken to mean the notice of `em/0.2`. **Alternative:** by the letter of `interface.md`, `escalated` is now one of the events in the table, so `with_person` with cause `null`. The rules do not decide it, since this is only a matter of the form; `interface.md` could name the exception.

## 29. What is left of a withdrawn notice? (G3)

- "Notices about the attempt before that wait for the agent, or whose handing over is not confirmed, are withdrawn" (G3)
- "Messages are given whole and always in the order of `seq`, notices and answers included, also those that were never delivered." (12-broker.md)

**Trace:** 0 task D 5; 1 b takes it; 6 `uncertain`, b takes the notice; 8 given back; 8 b confirms the notice; the person reads the conversation.

**Chosen:** its delivery is `expired`: it is never handed over again, and a late confirmation or release changes nothing. The person still finds it in the conversation. **Alternative:** it is deleted, or the late confirmation is still recorded, since the host did show it. No agent sees a difference.

# 2026-12-26: the second outside review

What `broker.mjs` does differently now: A3 to A5 (attempts on questions and notices), D8 (tasks that a new session would not take), S3 (`decline`), P2 (the question how it stands is withdrawn). It already did what the new sentences in the delivery states, D2, D6, D7, S2, P4, G3 and G4 say; the tests check that. S5, the end of D3 and the change-over are for adapters and people.

| Note | Now |
|---|---|
| 6 | Settled (delivery states, D6): "whether an earlier number was confirmed before it, after it or not at all". As chosen |
| 11, 22 | Confirmed (S2, P4): every `accept` that was answered is remembered; the answer to an old name shows "the state that holds then", and the content is the one "that was sent with it". As chosen |
| 23 | Almost settled: S2 now says "also if it says the same" instead of "whatever it says", so nothing speaks for the alternative any more. As chosen: `not_open` |
| 24 | G3 as before, and what an adapter already holds names its attempt (A5) |
| 28 | Settled by `interface.md`: no `says`, "whatever the reason" |
| 29 | Settled in substance (G3): "not handed over any more". That the person still finds the notice in the conversation is still only my reading |

Still open: 3, 8, 10, 15, 25, 27.

## 30. A question sent again with the same `id` (A4, P4)

- "asked again while the first is not over, it is a repeat. If it then names the present attempt, and that attempt has waited for no question yet, the request waits for the first one." (A4)
- "A repeat changes nothing." (P4)

**Trace:** 0 a sends task T, b confirms; 1 b asks Q with `attempt: 2`, though the present one is 1, so T does not wait; 3 T is given back and is now attempt 2; 5 b sends Q again, with the same `id` and content.

**Chosen:** T waits for Q from 5 on: A4 does not ask how the question was repeated. The same holds for a remembered second `id`. **Alternative:** only a new `id` asks again; the same `id` only repeats a lost answer and changes nothing. It can happen only if a question named an attempt that was still to come.

## 31. An attempt on a question about something that its sender does not owe (A3, A4)

- "on an `ask` or `task` without `reply_to`, is refused with `invalid`" (A3)
- "An `ask` or `task` whose `reply_to` is a request that its sender owes names the attempt" (A4)

**Trace:** 0 a sends an `inform`; 0 a sends an `ask` about it with `attempt: 7`.

**Chosen:** taken; the number is part of the content and has no other effect. The same for a request that the sender itself made, and for one that is closed. **Alternative:** `invalid`, because there is no attempt that it could name.

## 32. Which tasks can the person not give back? (D8)

- "each `open` task for its agent whose sender it does not take tasks from goes to the person as `escalated`" and "As long as such a session is live, the person cannot give the task back" (D8)
- "The person can give back everything that is with them" (G1)

**Trace:** 0 task; 1 b confirms; 2 b's program ends: `uncertain`; 3 a new session of b begins that takes no tasks from a; 3 the person gives it back.

**Chosen:** `denied`, for every task whose sender the live session does not take tasks from, however it came to the person: the reason that D8 gives fits all of them. **Alternative:** "the task" is only one that D8 itself escalated; then this one would be handed to that session. G1 should name the exception.

## 33. Is somebody woken when the tries are used up? (D7)

- "Something **waits** for a session, so that it is woken, only if it can be handed over now" (D7)
- "This is also so when its attempts are used up: only a take finds that out, and nobody may be left waiting for it." (12-broker.md)

**Trace:** 0 task; b takes it at 0, 5, 10, 15 and 20 without confirming; 25 `pending`?

**Chosen:** yes, as in `em/0.2`: D7 names its two cases ("not while the request is with the person, nor in the 5 seconds after a release"), and this is not one of them. **Alternative:** no, by the letter. Then an idle session is never woken and the task never becomes `escalated`: a hole. D7 should name this exception.

## 34. A notice that an answer could not be delivered (A5)

- "A notice of the broker about a request names the attempt"; "for a notice about an `inform`, the field is absent" (`interface.md`)

**Trace:** task in attempt 2; b sends `done`; a takes it five times without confirming; the next take: b is told that its `done` failed.

**Chosen:** no `attempt`: the notice is about the message `done`, not about the request. **Alternative:** the attempt that the answer names.

## 35. The sender keeps hearing that it may still be running (P2, "Who is told")

- "`uncertain` by the outcome limit, and a live session has had it […] | That it may still be running" and "This holds also if the broker was stopped and learns only later that the program had ended." (P2)

**Trace:** 0 task O 10, confirmed; 8 the program of b ends; 10 the limit acts; 21 the broker notices the end.

**Chosen:** the question to b is withdrawn, and a still gets `running`, although nothing runs. **A hole, though a small one:** nobody corrects it, because I1 leaves alone what is with the person. The next session of b is told nothing either; only the list shows it. Possible: on withdrawing the question, the sender is told `unclear`.

## 36. `decline` after an earlier attempt was begun (S3)

- "`decline` says that nobody began." and "once the present attempt was accepted or `progress` was reported in it" (S3)

**Trace:** 0 task; b accepts and reports `progress`; interrupted; given back; b confirms attempt 2 and sends `decline`.

**Chosen:** taken, by the letter. **But** the sender then reads that nobody began, although attempt 1 had. No alternative follows from the text; it could say that nobody began *in this attempt*.

# 2026-12-26, last: the text answers 30 to 36

| Note | Now | `broker.mjs` |
|---|---|---|
| 30 | Settled (A4, P4): "An `id` that was sent before, the first or a remembered one, changes nothing here either" | **Changed**, to the alternative: only a new `id` makes a request wait again |
| 31 | Settled (A4): "the number has no effect" | As chosen |
| 32 | Settled (D8, G1): "however the task came to them" | As chosen |
| 33 | Settled (D7): the exception is named | As chosen |
| 34 | Settled (A5): such a notice "names none" | As chosen |
| 35 | Written down as a cost: "the sender is told no more" | As it was |
| 36 | Settled (S3): "nobody began in this attempt" | As it was |

Still open: 3, 8, 10, 15, 25, 27. No new doubt.

# 2026-12-26: "Check first" (C1 to C9)

In the traces b's conversation changes at 2 ("interrupted"), unless something else is said. The task is `uncertain` then and the check waits for b.

## 37. The conversation changes while a check is handed over, not confirmed (C7)

- "If the session ends or its conversation changes before the confirmation, the check waits for the next one, like any notice that was not confirmed." (C7)
- Any other notice does not do that when only the conversation changes: its claim goes on for its 5 seconds, and its confirmation still counts, since the session is the same (12-broker.md, 11 D3).

**Trace:** 0 task, confirmed at 1; 2 interrupted; 3 b takes the check; 4 the conversation changes again; 4 b confirms the check; 4 b takes.

**Chosen:** "waits for the next one" is taken to mean the next session *or conversation*. The claim ends at 4, the check can be handed over again at once, and the confirmation from the conversation before counts for nothing. Otherwise the check would count as confirmed by a conversation that is over, and nobody would be reminded (C6). **Alternative:** "like any notice": the take at 4 gives nothing, the confirmation counts, `checked` is `asked`, and the present conversation hears of it only through a list.

## 38. A request that is owed and a check, at rest (C6)

- "at most twice, after the requests that it owes, and only if there was nothing else to give" (C6)
- "In an inbox it stands after the `owed` items." (`interface.md`, only about the inbox)

**Trace:** the check was confirmed at 3; b also owes an `ask`; 4 b ends its turn.

**Chosen:** a request that is owed is something else to give. At 4 only `owed`; the check comes in a later take, once nothing is owed or due. **Alternative:** both in one take, `owed` first; "nothing else" then means deliveries, as in the table of `take` in 12-broker.md. "After the requests" fits that better, "only if there was nothing else" fits it worse. With the choice, a check can wait for two turns or more; with the alternative it cannot.

**Several checks** come together in one take, in the order of their tasks, each with its own count. Not said either.

## 39. Its own question about the task (C6)

- "**Reminded like a request.** As long as nothing was said about it […] the session […] is reminded of it" (C6)
- "While the debtor waits for its own question about the request, the request brings no reminder" (11 W3)
- "whose `reply_to` is a request that its sender **owes**" (A4), and "a request is owed […] only if" (D7): is a task that is with the person owed?

**Trace:** the check was confirmed at 3; 4 b asks a "Do you see build 41?" with `reply_to` the task; 4 b ends its turn.

**Chosen:** like a request: no reminder while the question is open, none is used up, and it comes after the answer. The inbox shows it all the same. As in the rest of this broker, a request that is not closed can wait for a question, also while it is with the person. **Alternative:** by the letter of C6 only this call or an outcome ends the reminders, so b is reminded at 4. The answer to the question brings no `with` item in either case, because the task is not live.

## 40. From which session may `request.checked` come? (C4, C5)

- "`not_yours` for anybody but the receiver", "`denied` if no check was confirmed in this attempt" (C5)
- "For every other session it does not exist" (C1), about a session that takes no tasks from the sender

**Trace:** b confirms the check at 3; its program ends at 4; 5 a new session, which takes no tasks from a, calls `request.checked`.

**Chosen:** taken, from any session and conversation of the receiver, as P2 has it for `done`. **Alternative:** only from the session that confirmed the check, as for `progress`, or only from one that takes tasks from the sender. **Worth deciding:** with the choice, a conversation that never was given the check can replace what the one that looked has said ("the last one holds"), and the person is not told that it was another.

## 41. "Not when […] T4 is the reason" (C1)

- "Not for an `ask`, and not when a limit or T4 is the reason" (C1)
- "Limits come first (D1), then this doubt, then the end of the sessions" (T4)

**Trace:** 0 task without limits; 1 b confirms; 2 the computer restarts.

**Chosen:** only the doubt (`time_unknown`) counts as "T4". This task becomes `uncertain` by the end of its session, without a cause, so by I1, and there is a check. **Alternative:** the whole restart is T4, and nobody is asked. Two tasks can differ only in an unmet start limit, and then only one is checked, though the work of both was cut off in the same way.

## 42. `checked` after the task is closed

- "`null`, `asked` (the check was confirmed and nothing said yet), `not_done`, `unclear`, or `found` if a `done` came after it" (the calls)
- "Giving back also forgets what was said" (C8; nothing about closing)

**Trace:** 3 the check is confirmed; 4 `not_done`; 5 the person closes the task.

**Chosen:** the last value stays: `not_done`, and `asked` if nothing was said, also when the task is `cancelled` or `expired`. `found` replaces whatever was said before it. **Alternative:** `null` once it is over without a result. `asked` for a closed task reads as if an answer were still expected.

## 43. Is somebody woken for a reminder of a check? (C6, D7)

- "Something **waits** for a session, so that it is woken, only if it can be handed over now: not while the request is with the person" (D7)
- "is reminded of it […] whenever it comes to rest" (C6)
- "`idle`: Any delivery is free, or a request is due and has reminders left" (12-broker.md, is something pending)

**Trace:** the check was confirmed at 3; 4 b reports `idle`; 4 `pending`?

**Chosen:** yes, while a reminder is left: like a request, and `pending` then says what a take at `idle` gives. **Alternative:** no, by D7, or because `idle` is not *coming* to rest. A reminder at `turn_end` also prolongs the turn, and after four prolonged turns none is given, as for everything else.

## 44. Interrupted when it was with the person already: nobody looks (I1, C1, C7)

- "What is with the person cannot be interrupted" (C7)
- "If the session ends […] before the question was confirmed, it is withdrawn, and nobody else is asked" (P2)

**Trace:** 0 task O 10; 1 b confirms; 2 `accept`; 10 `uncertain` by the outcome limit, b is asked how it stands and works on; 12 b's program ends; 13 a new session of b.

**Chosen:** by the letter, no check. **A hole:** this is the case for which the check was made, a program that ends in the middle of the work, and only because the deadline had passed the next session is asked nothing. The same after `escalated`. No alternative follows from the text; C1 could also ask when a session ends that had the task while it is with the person.

## 45. The task ends while the receiver looks (C2, D3)

- "it meets no limit" (C2); "its `"left"` is `null`" (`interface.md`); "With each message the broker says how many seconds the adapter has to begin showing it" (D3)

**Trace:** 0 task S 30; 1 b confirms and begins without `accept`; 2 interrupted; 3 the check is confirmed; 30 the start limit passes: `expired`; 31 b has found the finished work and sends `done`.

**Chosen:** by the letter: `not_open` at 31, for `request.checked` as well, and `checked` stays `asked`. b gets `unwanted` at 30 and can only use `inform`. **Alternative:** a confirmed check could keep an unmet limit from ending the task. Also by the letter: an adapter that took the check at 29 learns from `left: null` that there is no hurry, and may show it when the task is over.

## What the new rules changed in `test.mjs`

- Eight cases expected that the receiver of an interrupted `task` gets nothing. **C1** gives it the check: T4 (start limit), State 5, D7 (twice), I1, Told 4, Told 6 (twice). Each now expects exactly the check and otherwise the same as before.
- `request` also answers `checked` (`interface.md`), so every comparison of its answer contains it, `null` unless a case says otherwise.
- The comparison with the `em/0.2` broker cannot hold with a notice that `em/0.2` does not have: it changes what is taken, and with it when a session rests. It now runs `broker.mjs` without the one line in `interrupt` that makes the check, and stops with an error if that line is not found. **So it does not show that the check itself leaves the rest of `em/0.2` alone;** the cases and the other random tests have to show that.

Still open: 3, 8, 10, 15, 25, 27, and 37 to 45.

# After the next review: 46 to 52

## What became of 37 to 45

| Note | Now | `broker.mjs` |
|---|---|---|
| 37 | Settled (C7): the claim is over at once, a confirmation from before counts for nothing | As chosen |
| 38 | C6 has the same words as before; the choice stands | As chosen |
| 39 | Settled (C6): "it is not reminded, as with a request" | As chosen |
| 40 | Settled (C4): any session. Nothing is replaced any more, each finding is kept | As chosen; the findings are new |
| 41 | Settled (C1): "If the computer restarted and no limit was in doubt …" | As chosen |
| 42 | Settled (C4, the calls): it stays. `found` is gone, so an answered task keeps `asked` or what was said last | **Changed** |
| 43 | Settled (D7, C6): it wakes a session at rest | As chosen |
| 44, 45 | Written down as costs | As they were |

That an `ask` never counts as interrupted (I1) was added to the text while this was built. Before that sentence, `failed` and `decline` could be read as refused for a question too.

## 46. When does the sender of a `task` "owe" the request that it is about? (A4, D7)

- "If its sender owed the request and that is now `cancelled` or `expired`, or if the request is not closed and the number is not that of its present attempt, the `task` is refused" (A4)
- "A request is **owed** […] only if it is live and a delivery was confirmed since the last asking" (D7)

**Trace:** 0 a sends task 1 to b, which never takes it; 1 b sends c a `task` about it with `attempt: 2`. Or: task 1 is `uncertain`, and b names an old attempt.

**Chosen:** "owed" means that the sender is its receiver, whatever the state and whether or not anything was confirmed. Refused in both cases. "Is not closed" would make little sense with D7, because it includes what is with the person. **Alternative:** by D7, b owes nothing in either case, "the number has no effect", and the `task` is sent. For `cancelled` and `expired`, D7 leaves open whether "owed" asks for a confirmed delivery at some time before.

## 47. A check that was shown in time and confirmed after the delivery limit (C2)

- "the adapter has only the seconds until that limit to begin showing the check. When the limit passes and the text is still not visible, the check is withdrawn as in C8." (C2); "its numbers count for nothing" (C8)
- "If a claim is running then, the limit acts when the claim ends" (D1, about the message itself)

**Trace:** 0 task D 20; 1 b takes it, no confirmation; 2 b's program ends; 19 the new session takes the check (`left` 1) and begins to show it at once; 20 the limit; 21 the adapter confirms.

**Chosen:** by the letter: withdrawn at 20, and the confirmation counts for nothing. **A hole:** the adapter did all that C2 asks. The receiver has read the text and was asked to look, but `done` and `request.checked` are refused with `denied`, the list does not show it the text, and nobody asks again. Only `inform` is left. **Alternative:** as in D1, the withdrawal waits for the running claim of the check.

## 48. A task that was asked again in the next attempt (A4, A6)

- "asked again with a new `id` while the first is not over, it is a repeat. If it then names the present attempt […] the request waits for the first one." (A4)
- "if it is not closed, those of earlier attempts" (A6)

**Trace:** 1 b gives task 2 on to c for attempt 1; 2 interrupted; 3 given back; 4 b sends the same task again with `attempt: 2`: a repeat, and attempt 2 waits for task 2; 5 interrupted again, the check is handed over.

**Chosen:** the attempt that the stored message names, so task 2 is still one "of an earlier attempt" and stands in `open_tasks`. **But** by "SHOULD cancel what is no longer wanted" the receiver may then cancel just the task that the present attempt waits for. **Alternative:** a task that the present attempt waits for, or that was asked again in it, is not named.

## 49. Several sessions and several requests at the same moment (T1)

- "What happens to several requests at the same moment goes in the order of their messages, and of several sessions in the order in which they were opened." (T1)

**Trace:** 0 session c is opened, then b; 0 task 1 to b, task 2 to c; both are idle with their reminders used up; 3 one `tick`.

**Chosen:** first by session, then by message within each: task 2 is `escalated` before task 1, and the sender is told in this order. The same if both programs ended. **Alternative:** all requests in the order of their messages, whoever's they are. For programs that end, the first is clearly meant ("then the sessions in the order in which they were opened", `interface.md`); for reminders it is not said.

## 50. The same finding again, after the task was closed (C4, C5)

- "The same one again in the same attempt […] changes nothing […] So a call that is sent again after a lost answer covers up nothing newer." (C4)
- "`not_open` if the request is closed, or the attempt is not the present one" (C5)

**Trace:** 4 `unclear` is recorded, the answer is lost; 5 the person closes the task; 5 the same call again.

**Chosen:** `not_open`: C5 has no exception. The receiver then believes that its finding was not recorded, unless it reads the list. **Alternative:** `null`, as a message with the same `id` is recognized before the state is looked at (A2).

## 51. Which limits bound the showing of a check? (C2, D3)

- "the adapter has only the seconds until **that** limit" (C2, the delivery limit)
- "until the first moment at which a limit would act if nothing else happened" (D3, "with each message")

**Trace:** 0 task D 20, S 10; 1 b takes it, no confirmation; 2 interrupted; 3 the check is handed over. At 10 the task ends as `expired`.

**Chosen:** 17, the delivery limit alone, as C2 and `interface.md` say. The adapter may thus begin to show a check at 15 for a task that ended at 10. **Alternative:** 7, the first limit that would end the task or the check. Without a delivery limit `left` is `null` although the same can happen.

## 52. Who may only look can give the work on (A4, C2, I1)

- "**A `task` is given on only for work that is still wanted.**" (A4); "**It is asked to look, never to work.**"; "it […] permits nothing" (C2); "A new conversation does not inherit the request: not the duty, not a permission" (I1)

**Trace:** 1 b confirms task 1; 2 interrupted; 2 the check is confirmed; 3 b sends c a `task` with `reply_to` task 1.

**Chosen:** by the letter of A4 it is sent: task 1 is not closed, and the number is right. c is handed ordinary work. **A hole:** nobody has permitted that work a second time, and it may be done already; that is what the check is meant to prevent. The same while a task is `escalated`, or has a start limit and was not accepted. No alternative follows from the text. A4 could refuse a `task` about a request of its sender that is with the person; an `ask` would still be possible, for looking.

## What the text changed in `test.mjs`

- `request` also answers `interrupted`. **I1** makes it `true` in 23 places in older cases where a task had been interrupted; nothing else in them changed.
- **C4** (`failed` and `decline` from the interruption on, findings kept, no `found`), **C5** (visible text and an interruption instead of a confirmed check), **C8** (giving back forgets nothing) and **C9** (`interrupted` instead of `checked`, also without a check) changed the cases of these rules. The case "before the confirmation `failed` is taken" is gone: C4 now says the opposite, and a new case holds that.
- **C2**: a check in a case with an unmet delivery limit now has seconds in `left`.
- **A4**: one case of A3 sent a `task` for attempt 3 of a request in attempt 1; it is refused now.
- The comparison with `em/0.2` leaves out two more things that only `em/0.2` takes: `failed` and `decline` after an interruption (C4), and a `task` for a request that its sender owed and that is `cancelled` or `expired` (A4). It ignores the new fields `interrupted` and `open_tasks`.
- In the random traces findings and `open_tasks` are rare; what holds these rules are mainly the cases.

Still open: 3, 8, 10, 15, 25, 27, and 46 to 52.

# The text settles 46 to 52: 53 to 57

| Note | Now | `broker.mjs` |
|---|---|---|
| 46 | Settled (A4): "whose sender is the receiver of the request […] whether or not anything of it was confirmed" | As chosen |
| 47 | Settled (C2): the check has the delivery limit "as if it were its own", and a running claim is waited for | **Changed**, to the alternative. `left` now contains the claim, as for a message: taken at 19 with the limit at 20, it is 5 |
| 48 | Settled (A6): "except the one that the present attempt waits for" | **Changed**, to the alternative |
| 49 | Settled (T1): limit by limit, "otherwise session by session" | As chosen |
| 50 | Settled (C4): "refused like any other" | As chosen |
| 51 | Settled (C2): "No other limit counts for the time in which a check may be shown" | As chosen |
| 52 | Settled (A4): `denied` while the request is with the person, unless the attempt was accepted or reported on and not interrupted | **Changed** |

## 53. A check with a limit, and the computer restarts (C2, T4)

- "**the check has that limit too, as if it were its own**, and D1 to D3 hold for it" (C2; T4 is not named)
- "What still had a delivery or start limit to meet is not handed over […] The limits go on counting what has surely passed." (T4, which then names only `task`, `ask` and `inform`)

**Trace:** 0 task D 20; 1 b takes it, no confirmation; 2 b's program ends; 10 the computer restarts, nobody knows for how long it was off; 10 a new session of b asks for what waits.

**Chosen:** the check stays, like the task that is with the person, and its limit counts what has surely passed: it is handed over with `left` 10. **Alternative:** by the first sentence of T4 the check is over at 10, because its limit may be long past. "It does not get round the delivery limit" speaks for this one, "D1 to D3" for the other.

## 54. Work that is not permitted yet can be given on (A4, S1)

- "whoever may not do the work may not have it done either" (A4, the reason for `denied` while the request is with the person)
- "With a start limit the receiver sends `accept` before it begins, and begins only if it is granted" (S1)

**Trace:** 0 task S 9; 1 b confirms, but sends no `accept`; 1 b sends c a `task` about it; 9 task 1 ends as `expired`, `not_accepted`.

**Chosen:** by the letter it is sent: the rule covers only what is with the person. The same for a task that is `open` and was never confirmed. **A hole:** c does work that was never permitted, and task 1 ends as if it could not have begun. **Alternative:** the reason taken as the rule: `denied` until the attempt was accepted, at least with a start limit.

## 55. A newer question takes the place of the one that was asked again (A4, A6)

- "except the one that the present attempt waits for" (A6); "A second one takes the place of the first" (12-broker.md)

**Trace:** as in 48, task 2 was asked again in attempt 2, which waits for it; 5 b also sends an `ask` about the request with `attempt: 2`; 6 interrupted, the check is handed over.

**Chosen:** the request waits for the `ask` now, so task 2 is named in `open_tasks` again, although attempt 2 has asked for it. **Alternative:** every task that was asked again in the present attempt is left out. The broker would have to remember which attempts asked for it.

## 56. The delivery limit ends the task while the claim of its check runs (C2, C8)

- "a running claim is waited for, and a confirmation in time meets it" (C2)
- "When the task is closed, in whatever way […] the check is over" (C8); "`task`, the work cannot have been permitted: `expired`, also if it was with the person"

**Trace:** 0 task D 20, S 90; 1 b takes it, no confirmation; 2 interrupted; 19 the check is taken (`left` 5); 20 the delivery limit of the task; 21 the adapter confirms the check.

**Chosen:** only the limit of the check waits. The task has no running claim, so it ends at 20, the check with it, and the confirmation counts for nothing. The adapter was told 5 seconds and had 1. **Alternative:** the limit of the task waits for the claim of the check as well; the task then ends at 24, or, if confirming the check only meets the limit of the check, also after a confirmation. The outcome for the work is the same, since nothing was permitted.

## 57. Accepted, with the person, and then the program ends (A4, I1)

- "unless this attempt was accepted or reported on (S3) and not interrupted (I1)" (A4)
- "A request that is with the person already stays as it is"; "A new conversation does not inherit the request: not the duty, not a permission" (I1)

**Trace:** 0 task O 9; 1 b confirms; 2 `accept`; 9 `uncertain` by the outcome limit; 12 b's program ends; 13 a new conversation of b sends c a `task` about it.

**Chosen:** by the letter it is sent: the attempt was accepted, and what is with the person is not interrupted. **A hole**, the same corner as note 44: the new conversation has no permission by I1, but may have the work done, which may be done already. **Alternative:** only the session that confirmed the text, as long as its conversation has not changed, as for `progress` (P2).

## What the text changed in `test.mjs`

- **C2**: "the delivery limit passes and the text is not visible: withdrawn" and the case of note 47 expected that a running claim is not waited for. In their place are cases for each way in which that claim ends.
- **A6**: the case of note 48 now expects that the task which the present attempt waits for is left out.
- **A4**: the case of note 52 now expects `denied`. The comparison with `em/0.2` also leaves out a `task` that is refused for this reason.
- The cases of notes 46, 49, 50 and 51 expect the same as before and now carry the name of the rule.

Still open: 3, 8, 10, 15, 25, 27, and 53 to 57.

# One principle in A4: 58 and 59

| Note | Now | `broker.mjs` |
|---|---|---|
| 53 | Settled (C2): "D1 to D3 and T4 hold for it" | **Changed**, to the alternative: the check is over at the restart, and nobody is told |
| 54 | Settled (A4): while the request is `open`, `denied` without a confirmed delivery or with a start limit | **Changed**, to the alternative |
| 55, 56 | Same words as before | As chosen |
| 57 | Settled (A4): only if "`progress` would be taken from the same session now" | **Changed**, to the alternative |

## 58. Accepted in time, but the time to begin is over (A4, S1, S2)

- "**Whoever may not do the work now may not have it done either.** So it is refused with `denied` while the request is `open` […] While the request is with the person …" (A4; nothing about `accepted`)
- "**0 left always means: do not begin.** Work that has begun goes on." (S1)

**Trace:** 0 task S 9; 1 b confirms; 2 `accept`, 7 seconds; b is held up; 20 the same `accept` again: 0, `too_late`; 20 b sends c a `task` about it.

**Chosen:** sent: A4 names no condition for `accepted`. The broker cannot know whether b had begun in time, and then giving a part on is right. **Alternative:** by the principle, `denied` once the time of the grant is over; that would also stop work that began in time and gives something on later. The text could leave this to the receiver, as in S1, and say so.

## 59. A `task` about a question (A4)

- "Whoever may not do the work now may not have it done either." (A4, about "the request in `reply_to`", so also an `ask`)
- "Answer it without changing anything, here or elsewhere. If that is not possible, decline with the reason `needs_task`." (02-protocol.md)

**Trace:** 0 a asks b; 1 b confirms; 1 b sends c a `task` about the question.

**Chosen:** sent, while the question is `open` and confirmed: it meets both conditions that A4 names. While it is with the person it is always `denied`, because a question is never accepted or reported on. **Alternative:** by the principle, always `denied`: whoever is asked may not change anything, so may not have it changed. For now, a sender without permission to give c tasks can reach c through a question to b, if b goes along.

## What the text changed in `test.mjs`

- **A4**: the cases of notes 54 and 57 now expect `denied`. In "only in the present attempt" b confirms attempt 2 first. In "expired" of A6 the request is now an `ask`: a task about which something could be given on may have begun, so it does not end as `expired` any more.
- **C2**: the case of note 53 now expects that the check is over.
- The comparison with `em/0.2` also leaves out a `task` that only `em/0.3` refuses with `denied` because the request is `open` and not confirmed.

Still open: 3, 8, 10, 15, 25, 27, 55, 56, 58 and 59.

# After the second review of em/0.3: 60 and 61

58 and 59 are settled as chosen: the text now names both among its known limits ("The broker does not know whether accepted work began in time"). Until now a `task` about a request that was answered, failed or declined was sent; A4 now refuses it ("closed, in whatever way").

**Settled since, both in D9:** 60 as chosen ("it waits on"). 61: the broker finds it out "in the first take in which it would have been handed over", which is what `broker.mjs` did already.

**A mistake of mine, no doubt about the text:** the notice that a `cancel` could not be delivered had the `state` of the withdrawn request. It is about the `cancel`, which is no request, so `state` is `null`. The row `about` names "an answer or `inform`" there, and could name the `cancel` too.

## 60. Something else waits, but it is not handed over (D9, D7)

- "If nothing else waits, a take at `idle` or `turn_end` goes on as if it were not there" (D9)
- "As soon as any other message or notice is handed over, it comes along" (D9)
- "a message whose five tries are used up still wakes the session, because only then does the broker find that out and tell somebody" (D7)

**Trace:** 2 b sends a an `inform`; a takes it five times, from 3 to 23, and confirms none; 24 b sends an `accept`; 28 a is idle, is woken because of the `inform`, and takes.

**Chosen:** by the second sentence. The `inform` is found to have failed, nothing is handed over, and the `accept` waits on. **Alternative:** by the first: something else waits, so the `accept` is handed over, alone, and prolongs a turn.

## 61. An `accept` whose five tries are used up (D9)

- "This holds also for one whose five tries are used up." (D9, right after "In work, and when the session asks for its inbox, it is handed over as before")

**Trace:** a takes the `accept` at 2, 7, 12, 17 and 22 and confirms none; 27 a is idle.

**Chosen:** "this" is the whole rule. a is not woken, and a take at rest finds nothing out: b, who sent the `accept`, is told only when a takes in work, asks for its inbox, or something else is handed over at rest. That can be never. **Alternative:** it wakes nobody, but a take at rest that happens anyway finds it out and tells b, since that gives a nothing.

## What the text changed in `test.mjs`

- **I1**: seven cases expected that a task with the person is not interrupted when the program ends, the conversation changes or the computer restarts. They now expect `interrupted`, and with it that `failed` is refused and `request.checked` is taken (C4).
- **A4**: the case "for one that was answered it is sent" now expects `not_open`.
- **A2, C4**: the helpers name `"findings": "all"` and a `key` made from the word and the note. Cases of their own name other numbers and keys.
- **`state`**: every case and every random trace asks for the state of the request after each notice and each reminder of a check, and compares. So most cases do not name it.
- Random traces: a task with the person may now be interrupted while `escalated`, and two findings of an attempt may have the same words. They give work on more often, because `open_tasks` hardly ever came up before. New: at rest no `accept` comes alone.
- The comparison with `em/0.2` also leaves out a `task` about any closed request that its sender received.

Still open: 3, 8, 10, 15, 25, 27, 55 and 56.

# The newest five findings: 62

Changed in `broker.mjs`: with the sixth finding of an attempt the oldest one goes, and a decision is compared with all that were reported (C4, A2). The new words of D9 need no change: the driver's host has no limit of size. Nor do those of C6, D7 and the calls: the broker did that already, or they are for the adapter.

## 62. A finding that went is sent again (C4)

- "The same `key` again in the same attempt, with the same word and note, is the same finding sent again after a lost answer, and changes nothing, also if another came in between."
- "With the sixth the oldest one goes, and its `key` with it."

**Trace:** 4 b reports six findings with the keys 1 to 6; the answer to the first was lost; 5 the call with key 1 comes again.

**Chosen:** by the second sentence it is a new finding: it is counted, comes last, `checked` follows it, and the finding with key 2 goes. **A small hole:** an old report covers up a newer one, which the first sentence is meant to prevent, and a decision that names 6 is refused with `conflict`. **Alternative:** the broker remembers the keys, or a hash, of all findings of the attempt, and only the texts go. The first sentence then holds without exception, but the list grows with each call.

## What the text changed in `test.mjs`

- **C4**: two cases expected that the sixth finding is refused. They now expect that it is kept and the first one is not.
- The random traces check that a finding goes only when five newer ones are kept.

Still open: 3, 8, 10, 15, 25, 27, 55, 56 and 62.
