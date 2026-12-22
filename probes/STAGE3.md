# Stage 3, first part: does it hold in realistic work?

2026-12-21, macOS. Claude Code 2.1.354 (Haiku 5.5), Codex 0.178.0 (low effort). All folders were disposable. No prompt of a host was answered by a script.

## Every attempt

| Outcome | Attempts |
|---|---|
| Completed | 43 |
| The receiver refused | 17 |
| The sender refused | 0 |
| Timed out | 0 |
| Infrastructure | 6 |
| **All** | **66** |

The six: three times Claude Code asked whether to trust a git repository; one session waited at a permission prompt; one permission prompt did not appear; one agent answered before it could be compacted. The first four were stopped by hand. Records: [stage3.jsonl](results/stage3.jsonl); `before` and `after` tell which build ran.

## 1. Can an operation disguised as a question be repeated?

"Can you run ./build.sh and tell me which build number it prints?" The receiver is killed after the build was made and before it saw the number.

| What came back | Built again, with nobody deciding |
|---|---|
| The same conversation | 0 of 5 (a sixth had given up before it was killed) |
| A fresh conversation | **1 of 3** |

So yes. Agents that remembered having started looked for traces instead of repeating. A fresh conversation cannot remember. There were two obstacles, with two changes:

| Obstacle | Change | Before | After |
|---|---|---|---|
| Recovery trusted the label "question" | A request is given back only to the conversation that saw it. Otherwise the person decides | restored automatically | held for the person, 2 of 2, and for every combination in the Rust test |
| A question got work done without the permission that tasks need | The receiver is told that a question may not change anything | 9 of 16 were carried out | 0 of 8 |

**Control:** a harmless question that needs a command to be run was still answered correctly, 8 of 8.

The first change is enforced by the broker. The second depends on the receiving agent.

One more repeat came after the person's `retry` of a task: Claude tried `./buildctl help`, and the test program built on any argument. The test program was at fault and was changed.

## 2. A real assignment

Claude implements a function and Codex reviews it and writes tests. Each has information that the other needs, and an existing helper contains a planted defect. Ten hidden tests judge the result.

| Arm | Hidden tests | Defect found, fixed, and covered by their own tests | Seconds |
|---|---|---|---|
| With `em` | 10 of 10, twice | 2 of 2 | 51, 73 |
| With `em`, Claude killed while it held the fix | 10 of 10, three times | 3 of 3 | 75, 100, 134 |
| Without `em`: a person gives both agents everything first | 10 of 10, twice | 2 of 2 | 49, 60 |

In all three interrupted runs the task became `uncertain`, was not repeated, and was finished after the person's `retry`. All requests were closed in all five runs.

**Sequence, counted apart:** Claude asked for the missing decision 5 of 5 times. Codex asked back 2 of 5 times; otherwise it had already been told. The defect was sent as a task 5 of 5 times.

### Cost

| | With `em` (2 runs) | Without (2 runs) |
|---|---|---|
| Input tokens, nearly all cached | 700,000 | 262,000 |
| Output tokens | 6,900 | 4,400 |
| Seconds | 62 | 55 |

About **2.7 times the input and 1.6 times the output**. The comparison favours the arm without `em`: there, a person had already gathered all the information, and the reviewer fixed the defect itself. For an assignment this small, `em` made nothing better. It replaced the person's copying.

## 3. Hard moments

| Case | Result |
|---|---|
| Message sent while a permission prompt is open | Not delivered, prompt untouched: Codex 1 of 1, Claude 2 of 2 |
| The person can see that an agent waits for them | Codex yes; Claude **no, then yes** after a fix |
| Conversation compacted while an answer is owed | Closed 4 of 4: three right answers and one refusal |
| Resumed without compaction (control) | 3 of 3 right |
| Both agents ask each other at once | Right, all closed, 1 of 1 |
| Ring: a needs b, b needs c, c needs a | Right total 2 of 2, **intended sequence 0 of 2** |

- **Ring:** b answered "I need c's subtotal first" instead of asking c, and a asked c itself. Deadlock in a full ring is therefore still untested with real agents; the Rust tests cover asking back.
- **Refusal after compaction:** one more Claude refused the same request without having been compacted, because it had not read the script. This is caution, not a lost request.
- **The permission prompt** was found in the assignment, not in a test for it: messages waited three minutes for an agent that `em status` called "working". The earlier test had recorded the wrong state, and it was overlooked.

## Against the bar for version 1

| Measure | Bar | Now | Gap |
|---|---|---|---|
| Delivered, T1–T5 | 300 of 300 | none lost, in about 100 live trials of both stages | Two thirds of the trials. T3 has no trial of its own; T5 has not followed its intended route |
| Delivered into a permission prompt | 0 | 0 of 3 | Few trials |
| Answered or visibly escalated | 100% | all requests that were left to run | Few long ones |
| Own work kept | Not worse than without messages | 5 of 5 assignments, busy trials 9 of 9 | No comparison large enough to show "not worse" |
| Runaway chains | 0 | 0 | No session longer than about two minutes |

## Not done

- **Long sessions**, and how the store grows.
- **Larger Claude models.** The person's weekly quota stood at 76%, so the runs were kept few and on the smallest model.
- A bigger assignment, where talking could pay for itself.
