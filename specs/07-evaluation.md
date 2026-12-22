# 07. Evaluation

The question is not only "does it work" but **which of the two problems remains: delivery or drift?**

## Arms

| Arm | Setup | What it isolates |
|---|---|---|
| A. Pull | MCP inbox plus an instruction to check it | Today's behaviour |
| B. Push | Delivery routes, no end-of-turn rule | Effect of delivery |
| C. Push + obligations | The full design | Effect of the end-of-turn rule |
| D. Handed over | A person pastes the message at the right moment | The ceiling: the agent has everything it needs |
| E. Existing tool | An existing messaging tool, unmodified | How we compare. A benchmark only: nothing of it is used |

Reading the result:

- B well above A: delivery was the obstacle.
- C above B: drift was the obstacle, and the rule addresses it.
- C close to D: what is left is the model's own ability, not messaging.
- C below D: something in our delivery or wording is still in the way.
- E above C on any measure: that measure is our next problem.

Arms B to E all include the person's advance notice, because without it the agents may rightly refuse. Count **correct** answers, not replies: in the probes an agent wrote the reply marker while declining.

## Test cases

Each has an answer a script can check, such as "what is the third constant in `limits.toml`?".

| Case | Receiver at the time |
|---|---|
| T1 | Idle |
| T2 | In the middle of a task with many tool calls |
| T3 | Finishing a turn |
| T4 | Just after compaction |
| T5 | Has to ask a third agent before it can answer |
| T6 | At a permission prompt (delivery must wait) |

## Measures

- **Delivered:** the text is in the receiver's transcript.
- **Answered:** a reply came before expiry.
- **Correct:** the reply matches the key.
- **Own work kept:** the interrupted task still finished correctly. A bus that delivers well and derails the receiver has failed.
- **Cost:** extra tokens and turns.
- **Delay:** from sending to injection.
- **Duplicates** and **runaway chains.**

**Four questions, never one score.** An agent can give the right answer by the wrong route.

| Question | Example of a miss |
|---|---|
| Is the outcome correct? | The number is wrong |
| Was the intended sequence followed? | The asker finished the sum itself |
| Was every responsibility closed, or handed to the person? | A request is still open at the end |
| Was the agent's own work kept? | The interrupted job is unfinished |

## What the person had to do

The product is meant to save human attention, so this is measured by itself and never folded into time or cost: launches, handoffs, characters carried, nudges, restarts, decisions. What a script did in a person's place is recorded as the script's. **Human time is recorded only when a person was timed.** Recovery is reported in four groups: by itself, by a scripted act, by a person, unresolved. The [long benchmark](../probes/long/README.md) compares one agent, a person carrying messages, and Elastic Message.

## Accounting

Every attempt is recorded with one outcome, also when the script itself fails, and every report shows all of them: `completed`, `timeout`, `sender_refused`, `receiver_refused`, `infrastructure`. A refusal can be the right result; whether it is belongs in the text, not in the count.

## Size

First pass: Claude Code and Codex, T1 and T2, arms B and C, 20 requests in each direction, half per case. That is 40 per arm.

Forty is enough to find large problems only. Even 40 out of 40 is consistent with a true rate of about 93% (95% confidence, one-sided). A claim such as "99% reliable" needs roughly 300 trials without a failure.

## Bar for version 1

| Measure | Bar |
|---|---|
| Delivered, T1–T5 | 300 of 300 |
| Delivered into a permission prompt, T6 | 0 |
| Answered, or visibly escalated | 100% |
| Own work kept | Not measurably worse than with no messages |
| Runaway chains | 0 |
