# What the specification still leaves open, third reading

Same form as before. "12" is specs/12-broker.md. Numbers `(N..)` in `broker.mjs` point here.

1. **[observable]** "A request the sender **has to answer**" (12 Waiting): also one that is with the person? *12 Waiting; 12 Send lets the debtor still answer such a request.* Seen when b asks back about an `escalated` or `uncertain` request and the person then retries it. (a) It counts: after the retry the request is paused until the question is closed, and comes along with the answer. (b) Only a live one counts: after the retry it brings reminders at once. **(a)**, because the debtor can still answer it. Medium/low.
2. **[observable]** "A repeat is recognised **before anything else is checked**" against "**Any call** for a session that has ended is refused with `denied`". *12 Send, 12 Sessions.* The same message sent again by an ended session: (a) `denied`; (b) a repeat. **(a)**: the sender is part of what makes a repeat, and an ended session is nobody. High.
3. **[observable]** A cancel of a request that was never given out: is that cancel message "addressed to" the debtor, who may then name it in `reply_to`? *12 New messages; 12 Cancel "the debtor hears nothing"; 12 Answers "goes to the other side".* (a) Yes, by its receiver. (b) No, there is no delivery: `not_yours`. **(a).** Only a debtor that guesses the id could show it. Medium.
4. **[observable]** Exact integers (02 Parts). The rule is clear; this program cannot follow it, because JavaScript has rounded the number before the program sees it. Not a gap in the text.
