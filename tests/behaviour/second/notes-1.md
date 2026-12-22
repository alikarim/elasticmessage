# Where the specification left a choice

Written by somebody who had only the folder's specs, schema, examples and trace README. "02", "03", "04", "05", "11" are the spec files, "README" is tests/behaviour/README.md.
Each entry: the question. *Looked*. **Chose**, why. Sureness. Numbers in `broker.mjs` such as `(N7)` point here.

## Time

1. Does a lease end by itself at `at`, or only in `tick`? *README "what a broker does by itself … it does in `tick`"; 03 diagram; 11 Delivery table "may be claimed again".* **Only in `tick`**: 03 draws it as a transition the broker makes. A broker that compares times inside `take` offers the message again without a tick. Low.
2. Is an ask that is past its time, but not yet ticked, still deliverable and answerable? *README; 11 Requests table.* **Yes, until the next `tick`**, same reason. Low/medium.
3. Is a limit reached at exactly 5 s / `expires_in_s`? *03 "5 s passed", "Life of an ask".* **Yes (>=).** Medium.
4. What wins when one `tick` ends a session, a life and a lease together? *11 tables, no order given.* **Order: sessions gone, then lives over, then leases.** So `expired` beats `uncertain`, and `uncertain` beats a failed delivery. Medium.
5. Is "20 per minute" a sliding or a fixed window? *03 Limits.* **Sliding 60 s, per agent name over all its sessions; refused messages and repeats do not count.** Medium.

## Sessions

6. `open` for an agent that still has a live session: refuse or replace? *00 Terms "at most one live session"; 02 Methods.* **Refuse with `denied`**; no error in the list really fits. Low.
7. Opening with the reserved names `broker`, `user`: which error? *02 Message table.* **`denied`.** Medium.
8. Is a gone session's call an error? *04 "nobody: it may look, not act".* **`send` gives `denied`; `take` gives `[]`; `state` and `conversation` do nothing; `confirm`, see 17.** Low.
9. Does the broker itself move the session state (`idle` to `working` after a take)? *01 "Adapter reports the session's state".* **No, only the adapter does.** Medium.
10. Can a session in `starting` receive? *01 states; 11 D6 forbids only blocked.* **Yes, treated as idle.** Medium.
11. "An agent that the person interrupted is left alone": how does the broker know? *03 rule 5, 01, 02, README.* No method or trace operation reports it. **Not implemented**; left to the adapter not asking. High that the spec is silent.

## Taking

12. What does each `point` give? *02 Methods names four points; 02 `timing`; 03 "The one rule".* No table says it. **`working`: messages with timing `soon`, never owed requests. `turn_end`, `idle`: every message, else what is owed. `inbox`: every message AND everything owed.** Medium/high.
13. `pending` has no `point`: which one is meant? *README; 02 `delivery.wait`.* **The one that fits the reported state: `working` as `working`; `idle`, `starting` as `idle`; `blocked` is false.** So a `turn_end` message is not pending while working. Medium.
14. How many messages does one take give? *02 says 8,000 characters leave room under a 10,000 cap on hook text, which suggests one message, or a cut by size; nothing says so.* **All of them, in one take.** Low/medium.
15. Does `inbox` give something to a `blocked` session? *11 D6 "Nothing is given" against 03 rule 6 "`inbox` always shows".* Contradiction. **D6 wins: `[]`.** Medium.
16. After the lease ends, is the state `queued` (03 diagram) or still `claimed` (11 table)? It decides whether a late confirmation counts before anybody claims again. **11: it stays `claimed`, may be claimed again, and a late confirmation with the newest number still counts** (D3). Medium/high.
17. Does a confirmation from a session that has meanwhile ended count? *11 D3.* **Yes, by the letter, if nobody claimed since**; it does not undo `uncertain`. Low/medium.
18. After `retry` and before the next take, the old claim number is still the newest. Does an old confirmation count? *11 D2 and the name of its test.* **No, a retry voids it.** High.
19. Is `repeat` true for a message that was confirmed and comes again through `retry`? *11 D4 marks "what was not confirmed"; 03 "the second copy is marked".* **Yes: true whenever it was given out before.** Medium.
20. Order of notices and messages. *00 principle 5.* **One sequence for both, lowest first.** Medium.
21. A label for `claim` used twice. *README.* **Both sets are kept under it.** Medium.
22. Does the debtor's `accept`, or a question about the request, prove that it was seen, when the confirmation was lost? *11 D3, D4.* **No; only a confirmation does, so it is given again as a repeat.** Medium.
23. A task was given, not confirmed, the lease ended, the session lives: D4 says give it again, I1 says a task that may have begun MUST NOT be. *11 D4, I1, N2.* **D4**, since the Interruption section starts with "when a session ends" and N2 accepts it for a live session. Medium.
24. Is a notice a delivery with claim, repeats and 5 attempts? *11 speaks of messages only.* **Yes, the same; if it fails, nobody is told.** Medium.
25. Is a notice still given if its request was closed meanwhile? *11 D5 speaks of the request.* **Yes.** Low/medium.

## Owed requests and reminders

26. Are all due requests given at one rest, or one at a time? *03 "it is given what it still owes".* **All, oldest first, each using one reminder.** Medium.
27. At which moment does a request become `escalated`? *03 rule 1 "At most 2. Then it is escalated"; 11 "the reminders are used up".* Could be with the second reminder, at the next rest, or in a `tick`. **At the next rest (`take` at `turn_end` or `idle`) that would need a third.** Medium.
28. Is `pending` true when all a take would do is escalate? *README "something to put in".* **No.** Then an adapter that takes only when something is pending never causes the escalation, and W5 would fail for it. The spec should say who triggers it. Low.
29. Does a rest that has messages to give also escalate or remind? *03 "If nothing is".* **No.** High.
30. Does a reminder count when given or when confirmed? *11 W1 "is given".* **When given.** `confirm` does nothing for owed items. Medium/high.
31. Can a request whose delivery is not confirmed be "owed"? *11 terms.* **No: until confirmed it is a delivery and comes as `message`.** Medium/high.
32. "2 times in a row": what breaks the row, besides `progress`? *11 W1, W2.* **Only the person's retry.** Not `accept`, nor being shown through `with` or `inbox`. Medium.
33. Is the sixth `progress` refused? *11 W2.* **No: stored and delivered, but resets nothing.** High.
34. Does `progress` use one of its 5 resets when there was nothing to reset, and does a retry give 5 new ones? *11 table says only "reminders from zero".* **Every progress counts; a retry does not renew them.** Medium/low.
35. Does the limit of 4 prolonged turns hold back messages too, or only reminders? *03 rule 3.* **Both: a take at `turn_end` that gives anything is a prolongation; the fifth gives `[]` and does not escalate.** Medium.
36. When does that count begin again? *03 "in a row".* **When a take at `turn_end` gives nothing (the fifth included), at a take at `idle`, or when `idle` is reported.** Low/medium.
37. Does the inbox show `escalated` and `uncertain` requests as owed? *03 rule 6; 11 "until it is closed or a person has been given it"; I1.* **No**, the person has them. Medium.
38. Does the inbox show requests that wait for the agent's own question? *03 rule 6 "always".* **Yes.** Medium/high.
39. Is one request shown twice in one take (as message and as `with`, or as `with` for two answers)? *02 "delivered together".* **No, once, at the first place.** Medium/low.

## Asking back

40. Does only an `ask` about the request pause it, or a `task` too? *02 "An `ask` whose `reply_to`"; 11 W3 "its own question".* **Only an `ask`.** Medium/high.
41. "Someone else" (03 rule 4), or also the requester (02)? **Both.** High.
42. Does a question that is itself `escalated` or `uncertain` still pause the request? *02 "until closed"; 11 W5 "waits for one that is".* **Yes.** High.
43. Which messages bring the request along as `with`? *02 "Its answer".* **`reply`, `failed`, `decline` to the question; not `accept` or `progress`.** Medium.
44. Is it still brought when the request is `escalated`, `uncertain` or closed? *11 I1, D5.* **No.** Medium/high.
45. Does `with` use up a reminder? *11 W1.* **No**, the agent was not about to rest. Medium.
46. If the question ends without an answer (expired, or closed by the person), is the asker told? *11 "the next link is given back".* **No notice; the request comes back as an ordinary reminder, and counts.** Medium.

## Interruption

47. When is an interrupted `ask` judged: at the end of the session, at `open`, or when the conversation is known? *11 I2, 02 `session.ref`.* A task: at the end, at once. **An ask: stays `open` until the next session names its conversation; a session that has not named one by its first `take` counts as another.** Judging already at `open` with `null` would give `uncertain` even if the same id is reported a moment later. Low.
48. The ask was given but never confirmed, the session ended, and the same conversation returns: `message` with repeat (11 Delivery table) or `owed` with interrupted (11 Interruption, "or may have been")? Contradiction. **`owed`, interrupted.** Low/medium.
49. Was a request "maybe seen" if its lease ended before the session did? *11 "or may have been".* **Yes, any claim since the last retry counts.** Medium/high.
50. At which point is the interrupted ask given back? *03 "same rule covers … a resumed conversation".* **As owed: at rest, after waiting messages, or in the inbox; not at `working`.** Medium.
51. Two reminders were used before the interruption. Given back, or escalated? *11 W1 "counts as one".* **Escalated at the next rest.** Medium.
52. How long does `interrupted` stay on? **The first time it is shown, in the inbox too.** Medium.
53. The conversation changes inside a living session. *11 I2, against "when a session ends".* **I2 holds: what the old one had seen becomes `uncertain`, ask or task. A first name after `null` is not a change; a report of `null` is ignored.** Low/medium.
54. Is anybody told when a request becomes `uncertain`? *03 tells the requester only for `escalated`.* **No notice.** Low.
55. Is the requester told when a request expires or the person closes it, and the debtor when the person closes it? *03, 11: not said.* **No notice.** Low.
56. Does the warning of I3 (`check_first`) come after every retry, also of an escalated ask, and also on later reminders? *11 I3.* **Yes, until the request is closed.** Medium.

## Failed deliveries

57. What happens to the *request* when its delivery fails? *11: delivery `failed`, sender told; the request table has no such event.* Left `open`, a task would stay so for ever, against W5. **`escalated`, with one notice.** Low.
58. The session ends during the fifth attempt of a message that is not a request. *11: "session ends: may be claimed again".* **Failed at once, no attempts are left.** Medium.
59. A confirmation that comes after `failed`. *11: only `claimed` can be confirmed.* **Ignored.** Medium.

## Sending

60. In which order are the checks made, if several refuse? *02 Errors.* **Same id; shape and parts; whose request; is it open; kind; for new messages: receiver, policy, hops, rate.** Same request/answer is looked for just before openness or limits. Low/medium.
61. "Same content" for the same `id`: which fields? *02 Hash: defaults left out.* **Sender, kind, `to`, parts, `reply_to`, timing, life, with defaults filled in (`null` = `soon`; `null` = 1,800 for an ask).** The spec never says that broker-set fields are outside the hash. Medium.
62. "Same sender, receiver and content" for an open request: do `reply_to`, timing and life belong to the content? *02 Kinds.* **`kind`, parts and `reply_to` do; timing and life do not.** Low/medium.
63. "While it is open": also `escalated` and `uncertain`? *02, 11 R5.* **Yes, all four.** Otherwise sending again goes round the person. Medium.
64. "The same answer sent twice returns the first result": which kinds? *02.* **The five closing kinds, and `accept` while accepted. Not `progress`, whose repetition has a meaning.** Medium.
65. May `accept` and `progress` be sent for an `ask`? *11 table: any request; 02 "I have taken the task"; 05 "for a task also".* **Yes, 11 is the rule.** Low/medium.
66. Which error for `reply` to a task, or `done` to an ask? **`denied`** ("refuses this … kind"). Medium.
67. Which error for `accept`/`progress` on a waiting request (R3)? *02: `not_open` means "already closed", which is untrue here.* **`denied`.** Low.
68. Which error if `reply_to` is missing, unknown or not a request? None fits. **`not_open`.** Low.
69. Which error for a bad `decline`, no parts, or a part that breaks a rule? **`unsupported_part`**; an unknown kind: `denied`. Low.
70. Which error for `retry` of a request that is not waiting? **`denied` if `open` or `accepted`, `not_open` if final or unknown.** Low.
71. State after the person's close. *11 lists three events and three states in one row.* **`cancelled`.** High.
72. `not_yours` or `not_open` when a stranger answers a closed request? **`not_yours`.** Medium.
73. `to` is empty, or has several names, for a request. **`unknown_recipient`; `ambiguous_recipient` (also if some are unknown). The same name twice is one.** Medium.
74. An `inform` to several, one of them unknown or not allowed. **All refused** (R6 "together or not at all"). Medium.
75. A message to oneself. **`denied`.** Low.
76. May a *task* go to another project, if the person named the sender? *04 rule 4 names "questions and notes" only.* **Yes, by the letter**; but then a question back about it is `denied`. Low.
77. Another project: `denied` or `unknown_recipient`? *02 Errors "this pair"; `agents.list` hides them.* **`denied`.** Medium.
78. Which launch's `tasks_from` and `project` count for an agent that is away? **The latest session's, judged at sending only.** Medium.
79. Hop limit 8: is hops = 8 allowed? *11 W6; schema maximum 8.* **Yes, 9 is refused.** High.
80. May a new message have a `reply_to` that the sender has no part in, or that is closed? **Yes; it only gives thread and hops.** Low/medium.
81. Are `accept`, `progress` and `cancel` delivered as messages? *02 "Send any kind of message".* **Yes, all; a `cancel` also when the debtor never saw the request.** Medium.
82. `to` given on an answer. *README says `[]`.* **Ignored; the receiver follows from the request.** Medium.
83. `expires_in_s` on other kinds than requests. *02 table has no limit; 11 speaks of the request.* **An unconfirmed delivery of any such message expires, silently.** Low/medium.
84. Does a retry give an ask a new life? *11 table: not said.* **No, the first end stands.** Medium.
85. Are ids and names checked against the schema's patterns? **No**: no error exists for it and the README shows no id format. Medium.
86. "Characters": code points, bytes or UTF-16, and how is `data` counted? *02 Parts.* **Code points; `data` as compact JSON.** Low.
87. "An integer must be exact as a double": **not checked.** JavaScript has already rounded it when the program sees it. High that a plain JS broker cannot see this.
88. A `reply` to an unanswered request while the debtor still waits for its own question: allowed? *11 table.* **Yes; the question stays open.** Medium/high.
