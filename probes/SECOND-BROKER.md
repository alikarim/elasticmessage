# A second broker from the specification alone

2026-12-21, no live agents. The question: **can somebody build a compatible broker from our pages, without reading our code?**

## Method

A fresh agent got a folder with the specification, the message schema and the [trace interface](../tests/behaviour/README.md), and wrote a broker in JavaScript. It noted every place where it had to guess. Then both brokers answered the same generated traces, and each disagreement was shortened to the few steps that cause it. After each round the *specification* was corrected, and the same agent followed the new text without being told how the two brokers differed.

Its commands were checked for paths outside its folder: none. **Limits of the independence:** it is the same kind of model that wrote the first broker, so both can share a misreading. Its context contained a part of the review that asked for this experiment; it says that no choice rests on it.

## Result

| Round | Places it had to guess | Traces that disagreed |
|---|---|---|
| 1, as published | 88 | **120 of 120** |
| 2, with [specs/12](../specs/12-broker.md) | 27 | 20 of 200 |
| 3 | 4 | **0 of 600**, then 0 of 500 with harder traces |

So the published pages were **not** enough. They said what must hold, and not what a broker does at each call.

Both brokers also matched the 32 [recorded traces](../tests/behaviour/vectors) available in that round.

## Kinds of disagreement

| Kind | Found | Resolved by |
|---|---|---|
| Defect in the Rust broker | 11 | Fixed, below |
| Missing or ambiguous specification | Most of the 88, and 25 of the 27 | [12](../specs/12-broker.md), written for this |
| Contradiction between pages | 3 in round 2 | The older sentence was corrected |
| Defect in the second broker | 1 | Fixed. The JavaScript broker now checks the original JSON token before accepting an integer. [Message shape tests](../tests/behaviour/vectors/message-shapes.jsonl) cover rounding of `9007199254740993` |
| Permitted difference | Which of several valid errors comes first; how much fits into one take; order of notices made at the same moment | Listed in 12 |

Three rulings changed the Rust broker without a defect, because the text allowed both: a repeat wins over a refusal, a reported rest starts the count of prolonged turns again, and `to` of an answer means nothing.

## Defects of the Rust broker

| # | Defect | Broke |
|---|---|---|
| 1 | A request that could not be delivered stayed open for ever, and nobody was told | W5 |
| 2 | After `/clear` inside a running program, the new conversation inherited what the old one may have done | I2 |
| 3 | The inbox hid what was owed while there were new messages | W1 |
| 4 | Text could be put into a session that had just become `blocked` | D6 |
| 5 | A waiting request came along before its question was closed, or twice | W4 |
| 6 | The warning "may already be done" was missing after some retries | I3 |
| 7 | Saying the same `progress` twice, or `accept` after a retry, did not count | R5 |
| 8 | Cancelling a request that was given out and not yet confirmed told nobody | R2 |
| 9 | A request that already waited for the person was announced again in each new conversation | – |
| 10 | **A task's text could be shown together with an answer before the task was given out.** After an interruption, another conversation then got the task without the person | I1 |
| 11 | A request that had come along was later called "interrupted" in the same session | – |

All eleven had passed the earlier tests. The [Rust regression tests](../crates/broker/tests/broker.rs) for cases 1–9 appear in order from `a_request_that_cannot_be_delivered_goes_to_the_person` through `a_request_that_already_waits_for_the_person_is_not_announced_again`. Both brokers can replay [case 10](../tests/behaviour/vectors/not-shown-before-it-is-given.jsonl) and [case 11](../tests/behaviour/vectors/brought-along-is-shown.jsonl).

**The simulation did not find number 10.** The broker with that defect passed 750 random worlds, although each world checks exactly that rule. The situation needs six steps in one order. The second implementer found it by reading.

## Later: reading conversations

`messages.list` was added to the specification and to both brokers the same way: again 0 disagreements in 300 new traces (48,322 questions). Writing it down raised a question that no trace asks: who is a caller whose session has ended? The Rust broker took such an agent for the person. It could end its own session and then read every conversation and, with a terminal, decide for the person. A [regression test on real processes](../crates/em/tests/processes.rs) covers this separate finding; now everything below an `em run` that has ended is refused.

## Later: limits, attempts and check first (`em/0.3`)

The rules for these were written first, and the second broker was changed from the text alone by an author who saw neither the Rust broker nor the model that a third program made of the rules.

| What was compared | Result |
|---|---|
| 10,000 random sequences with 6,899,683 questions | 0 disagreements |
| 8,049 sequences whose right answer comes from a model of the rules | Both brokers right in all |
| 143 sequences with an answer worked out by hand, now [traces](../tests/behaviour/vectors) | Both right in all |
| 176 rules broken on purpose in the second broker | All noticed |

**Agreement did not show that the rules were right.** Both brokers had already agreed on 10,000 sequences when two reviews of the text found nine mistakes, the same in both. Five of them could do work twice or close it wrongly.

Examples of recorded answers that check these risks today include

- [A repeated send after the original request ended](../tests/behaviour/vectors/another-name-of-a-request-that-is-answered-makes-no-new.jsonl).
- [Two copies competing for one permission](../tests/behaviour/vectors/two-copies-get-one-permission.jsonl) and [a permission from an earlier attempt](../tests/behaviour/vectors/permission-from-before-giving-back-is-gone-also-when.jsonl).
- [A new session that disallows the sender](../tests/behaviour/vectors/given-back-before-a-session-began-that-takes-no-tasks-from.jsonl) and [a late decline after progress](../tests/behaviour/vectors/too-late-to-decline-after-progress-that-was-reported.jsonl).
- [A delayed accept](../tests/behaviour/vectors/an-old-accept-ends-nothing-in-the-next-attempt.jsonl) and [a claimed notice from the previous attempt](../tests/behaviour/vectors/also-a-claimed-notice-about-the-attempt-before-does.jsonl).

## Recheck on 2026-12-28

With the Rust broker from `ccdb08e`, Node.js 24.15.0 and Python 3.15.2, seeds 1 through 10,000 produced 6,909,988 questions. There were no disagreements under the default comparison, which permits different error names when both brokers refuse a call. This is a separate run from the historical comparison above.

Both brokers also matched all 230 recorded traces, and both message readers matched all 185 message cases with `--strict`. That checks the expected answers, including error names. It does not establish that every rule has a portable test.

## Does "0 disagreements" mean anything?

Thirteen defects were planted in the Rust broker, one at a time.

| Checked with | Defects noticed |
|---|---|
| 24 random traces | 11 of 13 |
| 200 random traces, the default | the other 2 as well |
| The vectors | 13 of 13, with the one added for the inbox |

Some are rare: identical `progress` showed in 1 trace of 200. So a new rule needs a vector, not only random traces.

At first the traces missed three: no trace used up all attempts, or changed the conversation inside a session. So the first "0 of 600" was weaker than it looked. Both situations were added; the second row of zeros is with them.

Those random traces did not cover the exact limits of 8,000 characters and 24 levels, `file` and `url` parts, the wording of texts, the socket, and how a broker knows who calls.

## Run it

Use Node.js 22 or newer. The comparison requires a successful exit and one answer per question from each broker. By default two refusals count as agreement. Pass `--names` to compare their error names, or run the recorded examples with `--strict` to check them against the expected answers.

```
cargo build --release -p em-broker --example trace
python3 tests/behaviour/compare.py random target/release/examples/trace "node tests/behaviour/second/broker.mjs" 1 200
python3 tests/conform --driver "node tests/behaviour/second/broker.mjs"
```

[The second broker](../tests/behaviour/second/) is for tests only. Nothing in the product uses it. It should be changed only from the specification, by somebody who has not read the Rust broker for that question.
