# 12. What a broker does at each call

[11](11-guarantees.md) says what must hold. This page says what a broker does, so that two of them behave alike. It was written after a second broker had been made from the specification alone, and had to guess in 88 places ([result](../probes/SECOND-BROKER.md)).

Limits have the values of [03](03-delivery-and-obligations.md#limits). "Live" means `open` or `accepted`. "With the person" means `escalated` or `uncertain`. "Closed" means a final state.

## Time

- The broker's clock runs at least once a second. In this order it ends the sessions whose program is gone, expires requests, and escalates for idle sessions the requests that are due and have no reminders left. It does so even if a delivery is free: this must not depend on an adapter.
- A moment counts as reached at exactly its second.
- **A lease needs no clock.** Whether it is over is decided when somebody claims. Until then the old confirmation still counts.
- **The life of a request needs the clock.** Until the clock has run, the request can still be answered.

## Sessions

| Call | Effect |
|---|---|
| Open | Refused with `denied` if the agent has a live session, or belongs to another project; with `invalid` if the name is reserved or malformed. The state is `starting`. Then the interruption rules are applied, at once: a live request that was given out to any other conversation becomes `uncertain`. **A session that names no conversation is another conversation**, also if it names one later. **An `open` task whose requester this session takes no tasks from becomes `escalated`.** The person allowed it for an earlier session. All of these changes are made in the order of the requests |
| Conversation reported | The first name after none changes nothing. The same name changes nothing. **Another name means that the conversation has changed inside the program**: every live request that was given out becomes `uncertain` |
| State reported | `working` and `idle` also start the count of prolonged turns again |
| End | Every live task that was given out becomes `uncertain`. What was given out and not confirmed is `queued` again |

- "Given out" means claimed at least once since it was sent or last retried, whether or not that was confirmed.
- What was given out before the session named its conversation belongs to the conversation that it then names.
- A session that was never opened is refused like one that has ended. A report without a name for the conversation changes nothing.
- Any call for a session that has ended is refused with `denied`.
- Permission to give tasks, and the project, are those of the receiver's **live** session. Without one, a task is refused.
- A request that is already with the person stays as it is when sessions come and go.

## Is something pending?

A delivery is **free** if it is `queued`, or its lease is over, or another session holds it. This is also so when its attempts are used up: only a take finds that out, and nobody may be left waiting for it.

| State | Yes, if |
|---|---|
| `working` | A delivery with timing `soon` is free |
| `idle` | Any delivery is free, or a request is due and has reminders left |
| `starting`, `blocked` | Never |

A request is **owed** when it is live and its delivery was confirmed. It is **due** when it is owed and does not wait for the debtor's own question.

## Take

| `point` | Deliveries | Then |
|---|---|---|
| `working` | Those with timing `soon` | – |
| `turn_end`, `idle` | All | Only if nothing was given: requests that are due and have no reminders left are escalated; the others that are due are given back, each using one reminder |
| `inbox` | All | In any case, everything that is **owed**, also what is not due. This uses a reminder only for a request that is given back after an interruption and still has one left |

- Deliveries come in the order of `seq`, notices among them. Owed requests follow, oldest first.
- A claim is refused silently once the allowed attempts are used up: the delivery becomes `failed`, and the sender is told. **If it was a live request, it becomes `escalated`**, or a task would stay open for ever.
- `repeat` marks a message that was given out before, for any reason.
- "Interrupted" marks an owed request the first time it is shown to a session other than the one that last saw it.
- **After any retry** a request carries the warning that it may already be done, each time it is shown.
- **The request that waited comes along** with every message about the question that is given once the question is closed, any notice included, but only once in a take. The request must be owed. **One that was not given out does not come along**: showing it would not count as giving it out, and a later conversation would get it as if nobody had seen it. This uses no reminder, and counts as shown to this session.
- One take gives whole items, at least one, and as many as fit into the host's limit.
- At `turn_end`, after 4 prolonged turns in a row, nothing is given and nothing is escalated. A turn is prolonged by any take at `turn_end` that gives something. The count starts again when the agent rests, when a take at `idle` gives something, and when `working` or `idle` is reported.
- **At `idle`, a session that is `blocked` is given nothing.** The other points are proof that no prompt is open: a tool ran, the turn ended, or the agent asked.

| After a take | The session is |
|---|---|
| Something was given | `working` |
| Nothing, at `idle` or `turn_end` | `idle` |
| Nothing, at `working` or `inbox` | `working` |

(Nothing given to a `blocked` session at `idle` leaves it `blocked`.)

## Send

**The same message.** The content of a message is what its sender chose: kind, receivers, parts, `reply_to`, timing and life, with defaults filled in. For an answer, `to` does not count. A repeat is recognised before anything else is checked, so it is never refused because of the receiver, the rate or the hops.

| Sent again | Result |
|---|---|
| The same `id`, same content and sender | A repeat. The same `id` otherwise: `conflict` |
| Another `id`, and an `ask` or `task` with the same content is live or with the person | A repeat |
| Another `id`, and the same closing answer | A repeat |
| `accept` with the same content, while the task is accepted | A repeat. With other content: `not_open` |
| `progress`, `inform` | Never a repeat |

**New messages.** `inform`, `ask` and `task` go to agents of the same project; others are treated as unknown. An `inform` to several is sent to all or none. `reply_to` may name any message that the sender sent or that is addressed to it, also a closed one. The rate limit counts these three kinds over the last 60 seconds, per agent, without repeats and refusals. An `expires_in_s` on any other kind than `ask` and `task` has no effect.

**Waiting.** An `ask` **or `task`** whose `reply_to` is a request the sender has to answer pauses that request, confirmed or not, also if it is sent to somebody else than the requester. A second one takes the place of the first; the answer to the first then brings nothing along.

**Answers.** `accept`, `progress` and `done` belong to tasks, `reply` to questions, `failed` and `decline` to both. `to` is ignored: the answer goes to the other side. An answer does not have to wait for the debtor's own question. A sixth `progress` for one request is refused, or there would be no bound on them; a retry does not renew them.

**A late refusal.** `decline` says that nobody began. For a task that was accepted or had a `progress` since it was sent or last retried, it is refused with `denied`, also while the task is with the person. What was begun and stopped is `failed`.

**Cancel, and a close by the person.** If the request was never given out since it was sent, the debtor hears nothing. A retry does not change that: who saw it before is told. Otherwise the debtor is told, by the cancel message or a notice.

**Retry** does not give a request a longer life. **Retry of a task** is refused with `denied` while the debtor has a live session that takes no tasks from the requester: the person starts it again with that permission, or closes the request. Without a live session it is allowed, and the next one that opens decides.

## Notices

A notice comes from `broker`, goes to one agent, is about one message (`reply_to`), and is delivered like any message. If it fails, nobody is told. It is not withdrawn when its request closes.

| When | Told |
|---|---|
| A request becomes `escalated`, `uncertain` or `expired` | The requester |
| The person closes a request | The requester; the debtor too, if it was ever given out |
| A delivery fails | The sender. For a request, this and its escalation are one notice |

## Reading conversations

`messages.list` takes `limit`, and `after` or `before`, each a `seq`. It answers `{"messages": […], "more": …}`.

- **Only for the person.** An agent is refused with `denied`; it has its inbox.
- Messages are given whole and always in the order of `seq`, notices and answers included, also those that were never delivered.
- With `after`: the oldest `limit` messages after it. With `before`: the newest `limit` before it. With neither: the newest `limit`.
- `more` says whether there are others further on in that direction; with neither, whether there are older ones.
- A `seq` that no message has is a position like any other.
- `limit` is 1 to 200, 100 if missing. Another value, or `after` together with `before`, is `invalid`.
- Reading changes nothing: no delivery, no reminder, no state.

`requests.list` also names the open question that a paused request waits for (`waits_for`), also while that question is with the person.

"The person" is here any program of this user that never ran below a [launcher](04-security.md#who-is-calling) with a session. For reading, no terminal is needed: whoever could connect could also read the store's file.

## Which error

| Cause | Error |
|---|---|
| Malformed message, part, name or `id` (the forms are in the [schema](../schemas/)); a receiver named twice; a kind that does not fit the request; a refusal with anything but a reason; `reply_to` of a new message that does not exist | `invalid` |
| The receiver is unknown, in another project, missing, or the sender itself | `unknown_recipient` |
| More than 20 new messages in 60 seconds; more than 8 hops | `rate_limited`; `hop_limit` |
| More than one receiver for a request | `ambiguous_recipient` |
| An answer about something that is not a request, or is closed; a retry of what is not with the person; a close of what is closed or unknown | `not_open` |
| An answer by somebody else than the debtor, a cancel by somebody else than the requester, also if it is closed; `reply_to` of a new message between other agents | `not_yours` |
| A task without permission; `accept` or `progress` for what is with the person; a sixth `progress`; a late `decline`; a retry for a session that takes no tasks from the requester; an ended session; what only the person may do | `denied` |

**If several causes apply, any of their errors is right.** A refused call changes nothing.

## Left to each broker

The wording of texts, how many items fit into one take, which error comes first, the order of notices made at the same moment, which of several equal `accept`s around a retry counts as the repeat, how it stores things, and how it tells who is calling.

**The adapter's part:** an agent that the person interrupted is left alone because its adapter does not ask, not because the broker knows.
