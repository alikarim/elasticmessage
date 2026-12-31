# 12. What a broker does at each call

[11](11-guarantees.md) says what must hold. This page says what a broker does, so that two of them behave alike. It was first written after a second broker had been made from the specification alone, and had to guess in 88 places ([result](../probes/SECOND-BROKER.md)). Where the optional [history mode](03-delivery-and-obligations.md#receipt-modes) is supported, the delivery state machine applies only to acknowledged recipients. The same request and settlement rules apply to questions from either mode.

**How to read this.** Everything here binds, unless it says that it explains. "Is refused", "is not handed over" and the like mean MUST and MUST NOT. Rules with a label, such as D3, are named by it on other pages.

| Word | Meaning |
|---|---|
| **Live** | A request is live while it is `open` or `accepted`. A session is live while its program runs |
| **With the person** | `escalated` or `uncertain` |
| **Closed** | In a final state |
| **Handed over** | Claimed at least once since the last asking, whether or not that was confirmed. "In any attempt" says that earlier askings count too |
| **The last asking** | The sending, or the last time that the person gave the request back |
| **The sender, the receiver** of a request | Who asked, and who owes the answer |

Participant, program, adapter, shown and conversation are explained in [11](11-guarantees.md#terms). Limits that the sender does not choose have the values of [03](03-delivery-and-obligations.md#limits).

## Time

The broker's clock runs at least once a second, and does what is due although nobody calls. It applies the limits that are over (T1), then ends the sessions whose program is gone, then gives to the person the requests that are due and have no reminders left, if their session is at rest. It does so even if a message waits: this must not depend on an adapter.

- **T1.** Limits come before sessions. The broker applies every limit that is over before it does anything else with a request, in the same transaction. This holds also for a call that only reads or is then refused: what the limits did stays, and the call itself changes nothing. Whether anybody looks changes nothing: each limit acts once, at its own moment, in the order of these moments. In the same second: delivery, start, outcome. The end of a program counts from when the broker notices it, so limits that passed while the broker was stopped act before it. What happens at the same moment goes limit by limit in the order of the messages, and otherwise session by session in the order in which these were opened, and within a session in the order of the messages. Of two notices about one event, the one to the sender comes first.
- **T2.** At exactly its moment a limit is over, and so is a claim after exactly 5 seconds.
- **T3.** Limits count the time that has passed, also while the computer sleeps or the broker's program is stopped. Setting the clock changes nothing. If only the broker's program restarts, limits and claims go on.
- **T4. If the computer restarted and the broker cannot know how long it was off, it does not guess.** What still had a delivery or start limit to meet is not handed over: a `task` goes to the person as `uncertain`, an `ask` or `inform` ends as `expired`, and the sender is told. All with the cause `time_unknown`. The limits go on counting what has surely passed. The restart ends the claims, so limits come first (D1), then this doubt, then the end of the sessions. A `task` that is with the person already stays as it is; an `ask` with an unmet delivery limit ends then too. What is closed stays as it is. For the requests that were there at the restart, an outcome that did not surely miss its outcome limit is from then on marked `unknown` instead of in time (P5). That holds for the `reply` to a question too.

**The end of a claim needs no clock** otherwise: whether it is over is decided when somebody wants to claim the message again. Until then the old confirmation still counts (D6).

## Sessions

| Call | Effect |
|---|---|
| Open | Refused with `denied` if the participant has a live session, or belongs to another project; with `invalid` if the name is reserved or malformed. The state is `starting`. Then the rules for an [interruption](#interruption) are applied, at once: a live request that was handed over in any other conversation becomes `uncertain`. **A session that names no conversation is another conversation**, also if it names one later. Tasks that this session may not have go to the person (D8) |
| Conversation reported | The first name after none changes nothing. The same name changes nothing. **Another name means that the conversation has changed inside the program**: every live request that was handed over becomes `uncertain` |
| State reported | `working` and `idle` also start the count of prolonged turns again |
| End | Every live task that was handed over becomes `uncertain`. An `ask` or `inform` that was handed over and not confirmed is `queued` again |

- What was handed over before the session named its conversation belongs to the conversation that it then names.
- A session that was never opened is refused like one that has ended. A report without a name for the conversation changes nothing.
- Any call for a session that has ended is refused with `denied`.
- Permission to give tasks, and the project, are those of the receiver's **live** session. Without one, a task is refused.
- A request that is already with the person stays there, with its state and cause, when sessions come and go. It can count as interrupted then (I1).

## Is something pending?

A delivery is **free** if it is `queued`, or its claim is over, or another session holds it; but not while its request is with the person, nor in the 5 seconds after a release (D2). It is also free when its attempts are used up: only a take finds that out, and nobody may be left waiting for it.

| State | Yes, if |
|---|---|
| `working` | A delivery with timing `soon` is free |
| `idle` | A delivery is free that is not an `accept` (D9), or a request is due and has reminders left, or a check has a reminder left (C6) |
| `starting`, `blocked` | Never |

A request is **owed** when it is live and a delivery of it was confirmed since the last asking (D7). It is **due** when it is owed and does not wait for the receiver's own question.

## Take

| `point` | Deliveries | Then |
|---|---|---|
| `working` | Those with timing `soon` | – |
| `turn_end`, `idle` | All; an `accept` only beside something else (D9) | Only if nothing was given: requests that are due and have no reminders left go to the person as `escalated`; the others that are due are shown again, each using one reminder. If there was none, the check (C6) |
| `inbox` | All | In any case, everything that is **owed**, also what is not due. This uses a reminder only for a request that is shown again after an interruption and still has one left. Then the check (C6) |

- Deliveries come in the order of `seq`, notices among them. Owed requests follow, oldest first.
- A claim is refused silently once the five attempts are used up: the delivery becomes `failed`, and the sender is told. **If it was a live request, it becomes `escalated`**, or a task would stay open for ever.
- `repeat` marks a message that was handed over before, for any reason.
- "Interrupted" marks an owed request the first time it is shown to a session other than the one that last saw it.
- **After it was given back once,** a request carries the warning that it may already be done, each time it is shown.
- **The request that waited comes along** with every message about the question that is handed over once the question is closed, any notice included, but only once in a take. The request must be owed. **One that was not handed over does not come along**: showing it would not count as handing it over, and a later conversation would get it as if nobody had seen it. This uses no reminder, and counts as shown to this session.
- One take gives whole items, at least one, and as many as fit into the host's limit. Each has its own receipt ([what an item is](02-protocol.md#what-an-item-is)).
- At `turn_end`, after 4 prolonged turns in a row, nothing is given and nothing is escalated. A turn is prolonged by any take at `turn_end` that gives something. The count starts again when the session rests, when a take at `idle` gives something, and when `working` or `idle` is reported.
- **At `idle`, a session that is `blocked` is given nothing.** The other points are proof that no prompt is open: a tool ran, the turn ended, or the participant asked.

| After a take | The session is |
|---|---|
| Something was given | `working` |
| Nothing, at `idle` or `turn_end` | `idle` |
| Nothing, at `working` or `inbox` | `working` |

(Nothing given to a `blocked` session at `idle` leaves it `blocked`.)

## Attempts

- **A1. Each asking is an attempt, with a number.** The sending is attempt 1, and each giving back raises the number by one. Whoever is given the request, reminded of it or finds it in a list is told the number.
- **A2. An answer and a decision of the person belong to one attempt, and name it** in the field `attempt`. Left out, it means 1. This holds for `accept`, `progress`, `reply`, `done`, `failed` and `decline`, and when the person gives a request back or closes it. If the number is not that of the present attempt, the call is refused with `not_open` and changes nothing. So a late answer cannot end a newer attempt, and one decision that arrives twice counts once. The error tells a participant to report with `inform` what it did in the old attempt. What is sent again with the same `id` is recognized before this. **A decision also names what it was based on**: in `findings`, how many findings of this attempt (C4) had been reported when the person was shown them; left out, it means 0. If more were reported by now, giving back and closing are refused with `conflict` and change nothing, and the person is shown the newer ones. A number above what was reported is `invalid`. The attempt is looked at first. Looking at both and carrying out the decision is one step, in which no finding can come in between. **An answer or a `cancel` goes to the other side of the request.** If it names receivers in `to`, and that is not exactly the other side, it is refused with `invalid`, before anything else: whoever wrote it meant somebody else.
- **A3.** `cancel` withdraws the request, whatever the attempt. `attempt` on it, on an `inform` of a participant, or on an `ask` or `task` without `reply_to`, is refused with `invalid`, also if it is 1, and so is 0 anywhere. This is checked first. Where it is allowed, it is part of the content and of the hash, and 1 is the same as leaving it out.
- **A4. What is asked about a request belongs to an attempt too.** An `ask` or `task` whose `reply_to` is a request that its sender owes names the attempt for which it is needed, in the same field; left out, it means 1. If that is the present attempt, the request waits for the answer ([Waiting](#send)). If not, the question is sent all the same, but the request does not wait for it. **Giving back ends the waiting**: the old question goes on, but its answer comes alone and holds back no reminder. **A `task` is given on only for work that is still wanted.** This concerns a `task` whose sender is the receiver of the request in `reply_to`, whether or not anything of it was confirmed. It is refused with `not_open` if the request is closed, in whatever way, or if the number is not that of its present attempt. So a call that was held up on its way cannot begin work for an attempt that is over, also not after a later one has done it. New work that comes out of a finished request is sent without `reply_to`. **Whoever may not do the work now may not have it done either.** So it is refused with `denied` while the request is `open`, if no delivery of it was confirmed since the last asking, or if it has a start limit: first comes the `accept`. While the request is with the person, it is refused with `denied` unless this attempt was accepted or reported on (S3) and `progress` would be taken from the same session now (P2); how many reports there were does not matter. After an interruption that is never so. Only what was sent before with the same `id` is recognized first. An `ask` may still be sent, because it changes nothing. A `task` that was sent before that goes on by itself, whatever becomes of the request: the broker cannot know whether it is still needed. So the receiver is told which ones are still open (A6). Another attempt does not make it another question (P4): asked again with a new `id` while the first is not over, it is a repeat. If it then names the present attempt, and that attempt has waited for no question yet, the request waits for the first one. An `id` that was sent before, the first or a remembered one, changes nothing here either. About anything else than a request that its sender owes, the number has no effect.
- **A5. A notice of the broker about a request names the attempt**, in the field `attempt` and in its words. It is the one that the request has once the change is made, so "given back" names the new one. A notice about an answer or an `inform` that could not be delivered names none. What a notice says is meant for that attempt only, and is worded so that it stays right if it is shown late.
- **A6. What was given on is named.** When a request is withdrawn or given back, the receiver may have given tasks on for it. What it is handed then, the `cancel`, a notice of the broker about the request, or the request itself, names in `open_tasks` those that are not closed: tasks which the receiver sent with this request in `reply_to`. If the request is `cancelled` or `expired`, that is all of them; if it is not closed, those that name an earlier attempt, except the one that the present attempt waits for (A4); otherwise none. It is what holds at the handing over, in the order of the messages, and is left out if there is none. A reminder, and a request that comes along with an answer, do not name them. The text MAY say only how many there are, if the list is long; the field has them all. **The receiver SHOULD cancel what is no longer wanted before it gives the same work on again.** Nobody does that for it, and it stops nothing that has begun.

## Delivery

**Confirmed** means that the adapter has handed the whole text to the host. It does not show that anybody has read it, or understood it ([11](11-guarantees.md)). So:

- Whether work *may have begun* depends on the handing over, not on the confirmation.
- Whether work *is permitted* depends on the receiver's own `accept`, if there is a start limit.
- A request that was confirmed and never read stays owed. The receiver is reminded, and the limits for start and outcome still act.

Each handing over is a **claim** with a number that only rises, also after a retry:

| State | Event | Then |
|---|---|---|
| `queued` | Handed over | `claimed`, next number, one attempt used, 5 seconds |
| `claimed`, or `injected` with an unmet delivery limit | Confirmed with the latest number, by the session that claimed it, before the delivery limit or while the claim runs | `injected`: the delivery limit is met. Also after the 5 seconds, and also while the request is with the person (D6), even if an earlier number was confirmed before and the delivery is `injected` already |
| `claimed` | The 5 seconds are over | May be handed over again, with the next number |
| `claimed` | Released unshown (D2) | The claim is over and the attempt is not counted. From 5 seconds later it may be handed over again, with the next number |
| `claimed` | Handed over again | The earlier number no longer meets a limit. It can still show that the text was handed to the host (D6) |
| `claimed` | The session ends | An `inform`, or an `ask` whose conversation is resumed: may be handed over again. Otherwise I1 |
| `claimed` | The request goes to the person | Stays `claimed`, but the claim is over, and nothing is handed over |
| Any | The person returns the request to the receiver (G1) | `queued`. The count of five, all limits and the permission start anew, as the next attempt (A1). Earlier numbers count for nothing |
| `queued`, or a claim that is over | The delivery limit passes | `expired`. What becomes of the request is said [below](#when-a-limit-passes) |
| `claimed`, `expired` or `failed`, while the request is with the person | Confirmed with any number since the last asking whose message was shown, by the live session that claimed it | `injected`, so that the receiver may report (D6). A delivery limit that is over stays missed. Nothing is permitted |
| Any | Any other confirmation. Any release of a claim that is not the latest, or that is over. A confirmation of a claim that was released | Nothing changes |

- **D1.** After its delivery limit a message is not handed over. If a claim is running then, the limit acts when the claim ends: after its 5 seconds, or earlier with its release, with its session, or when the broker hands the request to the person for another reason than a limit. **The waiting limit then acts first, and the rest follows.** If another limit passes while this one waits, that one acts at its own moment, and this one has nothing left to do if the request is then over or with the person. **Closing goes first:** if the person closes the request or the sender cancels it, it is `cancelled`, and a waiting limit does nothing more. That is so while the claim runs. At the moment when it ends, the limit acts first (T1, T2).
- **D2. One message, one confirmation.** Several messages may be handed over together, but each has its own time left and is confirmed by itself, with its `id`. What was not shown is **released** at once, if it has a receipt, with a new method `delivery.release` that takes the same receipt as `delivery.confirm`: its claim ends, and it may be handed over again. It still counts as handed over, because the broker cannot check it. **It does not count towards the five times that a message is tried**: otherwise five tries in one second would use up a message that nobody has seen. Only a release while the claim runs does all this. One that comes after 5 seconds or later changes nothing, and that time counts. So that this does not go round in circles, the receiver is not handed the message again until 5 seconds after the release, also in a new session, unless the person gives it back before. A limit does not wait for these 5 seconds. So a message that is too late holds up no other.
- **D3. A message is shown whole or not at all.** With each message the broker says how many seconds the adapter has to begin showing it: until the first moment at which a limit would act if nothing else happened. That is the start limit, the outcome limit, or the delivery limit, which waits for the claim (D1), whichever comes first. Without a limit it says nothing. An adapter that has already learned, from a `cancel` or a notice, that a request is over or given back leaves out what it still holds of it, in the same way. The adapter checks the time once, right before it begins to show the message, and then shows it to its end. When the seconds are over, it leaves the message out and releases it at once, like everything that it does not show. Whether that still changes anything, the broker decides. The seconds can be longer than the claim; then the message may come a second time, marked as a repeat. It confirms after the end. **A reminder, and a request that comes along with an answer, have no claim, but they have such a time too**: until the outcome limit or an unmet start limit, whichever comes first. They cannot be confirmed or released; one that is left out counts as shown for the number of reminders. An answer never waits because of the request that comes along: if a host cannot take both, the adapter shows the answer and leaves out the request, which comes again with a reminder, or goes to the person if there is none left. **What was taken in one conversation is shown only in that one.** If the conversation has changed before an item is shown, the adapter leaves it out as if its time were over. An adapter reports a change of the conversation only when its calls for the old one are answered, and sends none for the old one afterwards. `delivery.wait` is not meant by this: it only gives a signal, belongs to the session and may go on.
- **D4. The receiver sees the text of a message only once a delivery of it was confirmed**, and from then on always. Before, a list says that something waits, not what. For a request that is with the person, the list says so, and not to begin: a new conversation may read there what an earlier one was given. The sender and the person always see it.
- **D5. No answer without a confirmed delivery.** Any answer is refused with `denied` until a delivery of the request was confirmed. **After the person gave it back, that means a new one**, as long as the request is `open`. The error says that the request comes again. If the request is closed, the error says that instead. While the request is with the person, any earlier one is enough. If only the confirmation got lost, the adapter sends it again first.
- **D6. A lost confirmation can be made good.** The latest claim can be confirmed also after its 5 seconds, and also while the request is with the person. **In time, that is before the delivery limit or while the claim still runs, it meets the limit**, whether an earlier number was confirmed before it, after it or not at all. Later, while the request is with the person, it still says one thing: the text was handed to the host. The receiver may then report what it did, and nothing is permitted by it. For this any claim since the last asking counts whose message was shown, also if a later one was released unshown. A delivery limit that it does not meet still acts at its moment, although the delivery is `injected`. The conversation that has the text is the one it was handed to: a confirmation that comes after the conversation changed does not pass it to the new one (P2). Both ways end when the person gives the request back, and when the session of the claim ends. What was confirmed before stays confirmed. If an answer is refused because of that, the error tells the receiver to report with `inform`.
- **D7.** Only an `open` request is handed over. A reminder of an `accepted` one is not a handing over. A request is **owed**, so that the receiver is reminded of it or finds it in its inbox, only if it is live and a delivery was confirmed since the last asking; that its text is visible (D4) is not enough. A session at rest is woken for three things: a message that waits for it, a request that it owes and of which it can still be reminded, and a check of which it can still be reminded (C6). A **message** waits only if it can be handed over now: not while the request is with the person, nor in the 5 seconds after a release. There is one exception: a message whose five tries are used up still wakes the session, because only then does the broker find that out and tell somebody. **A service that never comes to rest would never be reminded**, and nobody would hear that it forgot something. So such a service MUST take at `idle` at intervals that it sets itself and tells its person, also while it has other work. What it gets there, reminders included, and what goes to the person after the last one, is as for any session at rest. Then it may go on.
- **D8. A task goes only to a session that takes tasks from its sender.** Which senders these are, the person decides when they start the session. When a session begins, each `open` task for its participant whose sender it does not take tasks from goes to the person as `escalated`, without a cause, and the sender is told. This happens in one go with what I1 does then, in the order of the messages. The limits go on. As long as such a session is live, the person cannot give it a task from that sender, however the task came to them: giving it back is refused with `denied`, because it would be handed to a session that they did not allow it for. While no session is live they can, and the next one is checked like any other. An `ask` or `inform` needs no permission.
- **D9. An `accept` wakes nobody.** It tells the sender that somebody has taken the work on, and asks nothing of it. So it does not wake a session at rest, and does not prolong a turn. If nothing else waits, a take at `idle` or `turn_end` goes on as if it were not there: a reminder that is due is given without it. So what is handed over there is chosen as if there were no `accept`. If that is something, an `accept` that waits comes along, as far as the host can take it beside the rest; it never takes the place of anything. They are given in the order of the messages. In work, and when the session asks for its inbox, it is handed over as before. If nothing else can be handed over, because the tries of the others are used up, it waits on. That its own five tries are used up wakes nobody either: the broker finds that out, and tells somebody, in the first take in which it would have been handed over.

## Start

- **S1.** With a start limit the receiver sends `accept` before it begins, and begins only if it is granted, **and within the time that the grant gives it**. If it was held up, or does not know how long it was, it asks again with the same `accept`. **0 left always means: do not begin.** Work that has begun goes on. What to do then depends on the reason (S2). The text it is given says all this.
- **S2. One permission for each attempt.** `accept` needs a confirmed delivery since the last asking. The first one that is taken in an attempt has its permission. The answer names the state, the present attempt, and how much time is left: **until the start limit or the outcome limit of this asking, whichever comes first**. A delivery limit that was met does not shorten it. Without a start limit the answer names no time while the receiver may begin. The same `accept`, that is one with the same `id`, sent again is answered with what holds now, also after the task is over, and extends nothing. One with another `id` is another one, also if it says the same; while the task is `accepted`, it permits nothing and is answered with 0. **The broker remembers its `id` and content all the same**, for as long as the request is kept, and answers it by this rule when it is sent again. It is no message: no list shows it, nobody is handed it, and nothing can refer to it. The time left is 0 for one of three reasons, the first that fits:

  | Reason | When | The receiver |
  |---|---|---|
  | `over` | The task is not `accepted` any more, or the attempt is not the present one | Sends nothing. The task is closed, with the person, or comes again |
  | `taken` | Another `accept` of this attempt has the permission, or a report took it (S3) | Goes on if that was itself. Otherwise it does nothing |
  | `too_late` | It has the permission, and the time is over | Says so with `failed`, if it has not begun |

  When the same conversation asks again about the same attempt, the adapter sends the same `accept` again. Two copies of a task that reached two places thus get one permission.
- **S3. Work that is reported counts as begun.** While the task is `open`, `progress` or `done` without an earlier `accept`, in time, is taken as the `accept` too, uses up the permission of the attempt, and needs what an `accept` needs: a confirmed delivery since the last asking. This holds for every task, also without a start limit. While it is with the person, P2 holds instead. `failed` needs only D5. **`decline` says that nobody began in this attempt.** So for a task it is refused with `denied` once the present attempt was accepted or `progress` was reported in it, also while the task is with the person. Who began and stops says `failed`. `progress` makes the task `accepted`; `done` makes one change, to `answered`. So nothing that the broker knows was begun is ever recorded as not begun.
- **S4.** The cause of a missed start limit is `not_accepted`. The broker knows that nobody accepted since the last asking. It cannot know that nobody began.
- **S5. One start for each attempt.** The broker sees no work, so this is the duty of the adapter. A repeated answer to the same `accept` tells how much time is left; it is no second permission. If the adapter starts the work itself, or gives the receiver a check that stands in front of the command, it MUST record the start before the work begins, in one step in which only one can be the first, and let no second one through. If it cannot record it, or only hands over text, it MUST tell the receiver to begin only if nothing of this attempt was begun, by itself or by another part of it. If nobody knows, the person decides. **Work begins when somebody does it, not when it is put into a queue.** A service that accepts now and works later asks again right before it works, in the part that does the work, and does not begin if 0 is left.

## When a limit passes

A limit counts until it is met: delivery by the confirmation, start by the `accept`. Then it is over and done with, until the person gives the request back. **May the work have begun?** Yes, if a `task` was handed over at least once, in any attempt, and either has no start limit, or was accepted at least once, or `progress` was reported. Everything follows from this. **Limits, and T4, act only on what is not closed**: a request that is closed, and a delivery that is `expired` or `failed`, keep their result.

| | Result |
|---|---|
| `inform` | Delivery `expired`. The sender is told. A delivery that has `failed` stays so, and nothing more is told |
| `ask`, any limit, also if it is with the person | `expired`. A question changes nothing, so nothing is left open |
| `task`, the work cannot have been permitted | `expired`, also if it was with the person |
| `task`, the work may have begun | `uncertain`: the person decides. If it is with the person already, nothing changes |

Causes: `undelivered`, `not_accepted`, `unresolved`, `time_unknown`.

- **P1.** Passing a limit cancels nothing and stops nothing. No text may say so.
- **P2. A task that is with the person can still be reported on**, whatever the cause. `progress` is taken and passed on, and the task stays where it is; its work then counts as begun. It is taken only from the session that confirmed a delivery of the request itself since the last asking, and only as long as its conversation has not changed, also if that confirmation came late (D6); otherwise it is refused. A conversation that is resumed after a change does not get this back, and a confirmed check does not give it. So after an interruption there is no `progress`. At most 5 in all; after that the receiver can still finish, or use `inform`. `done` and `failed`, and `decline` as far as S3 allows it, are taken from any session, if a delivery was confirmed (D5). After an interruption only `done` is (C4). If a task goes to the person because of its outcome limit, a live session that has had it is asked how it stands. **That question is for this session only.** If the session ends, or its conversation changes, before the question was confirmed, it is withdrawn, and nobody else is asked. This holds also if the broker was stopped and learns only later that the program had ended.
- **P3.** `expired` is final. A late answer is refused, and the error tells the receiver to report with `inform` what it did all the same, without `reply_to` if the hop limit is reached.
- **P4. Sent again.** Because `expired` is final, the same request sent again after that with a new `id` is new. The same `id` gets the answer of the first. Before that, an `ask` or `task` with another `id` and the same sender, receiver and content is a repeat, also while it is with the person. **Different limits do not make it another request**: otherwise a sender that hears of a missed limit, and sends the task again with more time, would have it done twice. A repeat changes nothing, except that a request can wait for it again (A4). Its answer is that of the first sending, and names what holds:

      {"id": "msg_FIRST", "repeat": true, "state": "uncertain", "created_at": "…", "deliver_within_s": 60, "start_within_s": 300, "expires_in_s": 1800}

  `id`, `created_at` and the limits are those of the first request. **Within the protocol the new `id` is remembered as another name of the first request, for sending again only**, before the answer is given and for as long as the request is kept. Sent again with the content that was sent with it, not that of the first, it is told the first `id` and limits and the state that holds then, also after the request is closed or the broker's program restarted, and also if an equal request is live by then. With other content it is a `conflict`. **A sender that got no answer sends the same `id` with the same content again.** Only that is safe: a new `id` that reaches the broker for the first time after the end of the request is new work, and the broker cannot know that it was meant otherwise. So a new `id` after a lost answer is a decision to ask anew. The same holds for every other message that is answered as a repeat of an earlier one. Whether the limits are allowed for this kind is checked before all this. The limits count from when the broker has recorded the request: what was never recorded has no age. A sender that wants a fresh attempt although the first is not over sends `cancel` first; then the next one is new. That stops nothing that already runs. The same `id` with other content, which includes other limits, is a `conflict`.
- **P5. Late means at or after the outcome limit, counted from the sending, and nothing else.** An outcome (`reply`, `done`, `failed`, `decline`) of a request that has such a limit is marked `late`, or `unknown` after a restart of unknown length (T4), or not at all.

## The person gives it back

- **G1. The person can give back everything that is with them**, whichever limit has passed, except a task that the live session may not have (D8). The decision names the attempt that is with them (A2). They are shown how old the request is and what has passed; after a restart of unknown length, that it is at least so old.
- **G2.** This asks for the work anew, as the next attempt. All three limits count from now, and permission given before is gone. So a new attempt is not cut off by the old deadline, and an attempt that also takes too long comes back to the person. But the result is still late if it comes after the first deadline (P5).
- **G3.** The requester is told, so that it can cancel what it no longer wants. The receiver is told to check first. Notices about the attempt before that wait for the receiver, or whose handing over is not confirmed, are withdrawn, so that they are not handed over any more. One that an adapter already holds can still be shown; it names its attempt (A5), so it says nothing about the new one.
- **G4.** What was confirmed once stays visible to the receiver in a list. It does not count as confirmed for the new attempt (D5, D7). That the work may have begun stays true.

## Interruption

- **I1.** A live request that was handed over since the last asking becomes `uncertain`, **whether or not that was confirmed**, without a cause: a `task` when the program ends or its conversation changes, an `ask` when another conversation begins. The sender is told. **For a `task` the attempt then counts as interrupted**, until the person gives it back; an `ask` never does; that it is given again with a warning after an interruption, and that this uses a reminder, is said under [Take](#take). The receiver is not told that. For a `task` it is asked to check ([below](#check-first)). In its list the request is marked as being with the person (D4). If the same conversation is resumed, it is given its `ask` again. A request that is with the person already stays as it is, with its state and cause, and nobody is told or asked. **But a `task` that was handed over since the last asking then counts as interrupted too**, whatever brought it to the person: who comes afterwards does not know how it went either (C4, C9). A limit that waited for the claim acts before this (D1). A new conversation does not inherit the request: not the duty, not a permission, not the right to report `progress`. It may read the text (D4), be asked to check, and report a result. A service says itself which conversation it goes on with; if it names none, it is a new one.
- **I2.** The person can close every request that is not closed, also while a limit waits (D1). Interruption, `escalated`, giving back, closing and answers have no cause.

## Check first

After an interruption the work may be done, and often the receiver can find that out without doing anything. So it is asked. **It is asked to look, never to work.**

- **C1. Who is asked.** When a `task` becomes `uncertain` by an interruption (I1), the broker makes a notice for its receiver: the **check**. Not for an `ask`, and not when a limit or a doubt about the time (`time_unknown`) is the reason. If the computer restarted and no limit was in doubt, the end of the program is an interruption like any other. It waits for a session of the receiver, the live one or a later one, that takes tasks from the sender of the task (D8). For every other session it does not exist: it is not handed over and wakes nobody.
- **C2. What it is.** It carries the text of the task and three times: when the task was handed over first, in any attempt, when it was handed over last, and when the interruption was noticed, because a trace can only be matched with a time. It says not to begin, and to look without changing anything whether the work was done. It is handed over, confirmed, released and tried at most five times like any notice. **It is no handing over of the task**: it meets no limit and permits nothing, and the task stays with the person, who can decide at any moment. **It does not get round the delivery limit.** If the receiver may not see the text yet (D4) and the delivery limit of the task is still to come, **the check has that limit too, as if it were its own**, and D1 to D3 and T4 hold for it: it is not handed over after the limit, a running claim is waited for, and a confirmation in time meets it. When this limit acts, or the computer restarts before it is met and nobody knows for how long it was off, the check is over as in C8, and nobody is told. A check without such a limit outlasts the restart. If the text becomes visible before that in another way (D6), the check has no limit any more. No other limit counts for the time in which a check may be shown.
- **C3. Confirmed**, it counts as shown: the receiver sees the text of the task from then on (D4), and `done` is not refused for want of a confirmed delivery as long as the task is with the person (D5). The number of reminders of the request begins again at 0. **What the receiver may say does not depend on this confirmation, but on the interruption (C4)**, because it can find the task in its list as well.
- **C4. What the receiver can say after an interruption.** `done` with the result closes the task, as P2 allows. **`failed` and `decline` are refused** with `denied` in the interrupted attempt, from the interruption on and for every session: they would close the task on a conclusion, and the sender might simply ask again. The broker cannot tell a conclusion from a report of somebody who was there, so both go to the person, with the new call `request.checked`: `not_done`, or `unclear`, each with a note that says what was looked at and seen. That changes no state. Any session of the receiver can say it, as with `done`, also one that was not shown the check. **Findings are kept**, each with its attempt and time, in the order in which they came, also after the task is closed or given back. **Each has a `key`** that the caller makes up for it, a text of 1 to 64 characters. The same `key` again in the same attempt, with the same word and note, is the same finding sent again after a lost answer, and changes nothing, also if another came in between. With another word or note it is refused with `conflict`. Another `key` is another finding, also in the same words: somebody looked again and saw the same. So a caller makes up a new one each time it looked, also after a restart, and uses one again only to send the same again. After the task is closed or given back it is refused like any other (C5), and what was recorded stays. **Of each attempt the newest 5 are kept, and all are counted.** With the sixth the oldest one goes, and its `key` with it. If that one is sent again after all, it counts as a new one: better one report too many before the person than a decision that did not know the last. So the newest is never refused, and a decision that was made before it does not hold (A2).
- **C5. When the call is refused.** `not_yours` for anybody but the receiver. `not_open` if the request is closed, or the attempt is not the present one (A2). `denied` if the attempt was not interrupted, or if the receiver may not see the text (D4). `invalid` for another word, a missing or too long `key`, or a note that is empty or longer than a message may be; this is looked at first. It is not a message, so no conversation shows it. **Only the person and the receiver can read the findings, and only they see `checked`**, the word that sums them up. The sender is not told and finds neither in its list: a note can say things about the receiver's side that are not meant for others.
- **C6. Reminded like a request.** As long as the attempt is the present one, the task is with the person, and nothing was said about it, neither with this call nor with an outcome, the session that confirmed the check is reminded of it, in the same conversation, whenever it comes to rest: at most twice, after the requests that it owes, and only if there was nothing else to give. After three consecutive prolongations, the session rests at `turn_end` if only a check reminder is waiting. The check remains pending for `idle` without consuming a reminder. A fresh delivery or a due request can still prolong the turn a fourth time. A check reminder has no claim and no limit. When the session asks for its inbox it is shown too, whatever the count, and that does not count. After two reminders nothing more happens: the person has the task anyway. Another session or conversation is not reminded of it. As long as the receiver waits for the answer to its own question about the present attempt, it is not reminded, as with a request (A4). It does not matter whether it asked that before the interruption or while it checked: for this waiting, A4 holds for it as if it still owed the task, although that is with the person. When that question is closed, its answer comes alone, and the reminders go on. A reminder that is due wakes a session at rest, although the task is with the person. In the trials one of two agents nearly always needed a reminder.
- **C7. Once in an attempt.** What is with the person gets no check when it is interrupted (I1), so there is at most one in each attempt. If the session ends or its conversation changes before the confirmation, the claim is over at once, and the check waits for the next one, which can be the new conversation of the same program. A confirmation from before counts for nothing: the conversation that was shown it cannot answer any more.
- **C8. Withdrawn.** When the task is closed, in whatever way, or given back, or when a finding was recorded, the check is over: it is not handed over any more, it wakes nobody, nobody is reminded of it and no inbox shows it. If it is not confirmed yet, its numbers count for nothing. One that an adapter already holds can still be shown; it names its attempt.
- **C9. A result after an interruption is marked.** A `done` in an interrupted attempt carries `interrupted`, for the sender and for the person, whoever sends it and whether or not a check was shown. The mark says when it was reported, not how it was found: it may be concluded from traces. What the person is shown says that the receiver *says* that the work was not done, not that it was not.

## Send

**The same message.** The content of a message is what its sender chose: kind, receivers, parts, `reply_to`, timing, limits and `attempt`, with defaults filled in. A repeat is recognised before the receiver, the permission, the rate and the hops are looked at, so it is never refused because of them. What is checked before: the form of the message, the limits and `attempt` that its kind allows (A3, P4), and the receiver of an answer (A2).

| Sent again | Result |
|---|---|
| The same `id`, same content and sender | A repeat. The same `id` otherwise: `conflict` |
| Another `id`, and an `ask` or `task` with the same content, whatever its limits and `attempt`, is live or with the person | A repeat (P4) |
| Another `id`, and the same closing answer in the same attempt | A repeat |
| `accept` with another `id` | S2 |
| `progress`, `inform` with another `id` | Never a repeat |

**New messages.** `inform`, `ask` and `task` go to participants of the same project; others are treated as unknown. An `inform` to several is sent to all or none. `reply_to` may name any message that the sender sent or that is addressed to it, also a closed one; for a `task` see A4. The rate limit counts these three kinds over the last 60 seconds, for each participant, without repeats and refusals. A limit on a kind that has none is refused with `invalid`.

**Waiting.** An `ask` or `task` whose `reply_to` is a request the sender has to answer, and which names its present attempt (A4), pauses that request, confirmed or not, also if it is sent to somebody else than the one who asked. A second one takes the place of the first; the answer to the first then brings nothing along.

**Answers.** `accept`, `progress` and `done` belong to tasks, `reply` to questions, `failed` and `decline` to both. The answer goes to the other side (A2). An answer does not have to wait for the receiver's own question. A sixth `progress` for one request is refused, or there would be no bound on them; giving back does not renew them. When a `decline` is too late: S3.

**Cancel, and a close by the person.** If the request was never handed over in any attempt, the receiver hears nothing. Otherwise it is told, by the cancel message or a notice.

## Notices

A notice comes from `broker`, goes to one participant, is about one message (`reply_to`), and is delivered like any message. If it fails, nobody is told. It is not withdrawn when its request closes, except as G3, P2 and C8 say. **An adapter can read from its [fields](02-protocol.md#what-an-item-is) what it is about.**

### Who is told

The state after the limit decides, and the first row that fits.

| Event | Sender | Receiver |
|---|---|---|
| Expired, never handed over | That it was not delivered, or why it ended | Nothing |
| Expired, handed over | The same, and that it may have been seen | That it is no longer wanted, and not to begin. For an `inform`, nothing |
| `uncertain` by the outcome limit, and a live session has had it since the last asking | That it may still be running and was not cancelled | Asked how it stands |
| The outcome limit passes, and the task was with the person and stays there | That the deadline has passed and the person still has it | Nothing |
| `uncertain` by the outcome limit, but no live session has had it since | That it is not known what was done | That the person decides, and not to begin |
| `uncertain` by an interruption (I1) | Told, without a cause | A `task`: asked to check, and not to begin (C1). An `ask`: nothing |
| `uncertain` by another limit or by doubt (T4) | Told, with the cause | If it was handed over: that the person decides now, not to begin, and to report what it has done |
| `escalated`: reminded or tried in vain, or not allowed for the new session (D8) | Told | Nothing |
| Given back by the person | Told | Gets it again |

If the person had decided about a request, by giving it back, or was still to decide, they are told too when it expires. "Handed over" means at least once, in any attempt. **A session has had a request** if it was handed over to it and not released unshown. Each change and its notices are recorded once.

Besides:

| When | Told |
|---|---|
| The person closes a request | The sender; the receiver too, if it was ever handed over |
| A delivery fails | The sender. For a request, this and its escalation are one notice |

## Reading conversations

`messages.list` takes `limit`, and `after` or `before`, each a `seq`. It answers `{"messages": […], "more": …}`.

- **Only for the person.** A session participant is refused with `denied` and uses its inbox. A client that sends as a history participant reads through its separate operator access. Pairing alone grants no access to conversations.
- Messages are given whole and always in the order of `seq`, notices and answers included, also those that were never delivered.
- With `after`: the oldest `limit` messages after it. With `before`: the newest `limit` before it. With neither: the newest `limit`.
- `more` says whether there are others further on in that direction; with neither, whether there are older ones.
- A `seq` that no message has is a position like any other.
- `limit` is 1 to 200, 100 if missing. Another value, or `after` together with `before`, is `invalid`.
- Reading changes nothing by itself: no delivery, no reminder, no state. Limits that are over act first all the same (T1).

`requests.list` also names the open question that a paused request waits for (`waits_for`), also while that question is with the person. Who sees what in it: D4 and C5.

"The person" is here any program authorized to read the full history by the server. In the [local server](04-security.md#who-is-calling), a process outside agent launchers can read the store without a terminal. Authorization to send is a separate check.

## Keeping records

- **K1.** What is live or with the person is not deleted.
- **K2.** Deleting never looks like an outcome.

## Which error

| Cause | Error |
|---|---|
| Malformed message, part, name or `id` (the forms are in the [schema](../schemas/)); a receiver named twice; a kind that does not fit the request; a refusal with anything but a reason; `reply_to` of a new message that does not exist; a limit or an `attempt` where none is allowed; an answer or a `cancel` to anybody but the other side; a finding without its parts; a decision that names more findings than there were | `invalid` |
| The receiver is unknown, in another project, missing, or the sender itself | `unknown_recipient` |
| More than 20 new messages in 60 seconds; more than 8 hops | `rate_limited`; `hop_limit` |
| More than one receiver for a request | `ambiguous_recipient` |
| The same `id` or `key` with other content; a decision made before the last finding | `conflict` |
| An answer, a finding or a decision about something that is not a request, is closed, or is in another attempt; a `task` for such a request (A4); giving back what is not with the person | `not_open` |
| An answer or a finding by somebody else than the receiver, a cancel by somebody else than the sender, also if the request is closed; `reply_to` of a new message between other participants | `not_yours` |
| A task without permission; an answer before a confirmed delivery (D5); `accept` for what is with the person; `progress` that P2 does not allow; a sixth `progress`; a late `decline` (S3); anything but `done` after an interruption (C4); a finding where nothing was interrupted; giving back to a session that takes no tasks from the sender (D8); an ended session; what only the person may do | `denied` |

**If several causes apply, any of their errors is right**, except where a rule says what is looked at first. A refused call changes nothing by itself (T1).

## Left to each broker

The wording of texts, how many items fit into one take, which error comes first where no rule says it, how it stores things, whether it counts in seconds or finer, and how it tells who is calling.

**The adapter's part:** a participant that the person interrupted is left alone because its adapter does not ask, not because the broker knows.
