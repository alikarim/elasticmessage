# Does it help? 100 trials with and without Elastic Message

2026-12-26, macOS. Claude Code 2.1.358 (Haiku 5.5) asks, Codex 0.180.0 (low effort) works, except in [six trials](#every-trial). `em/0.2`, built from commit `c5b2478`.

**In short:** when an agent was interrupted, Elastic Message was the only one of four ways that neither repeated work nor forgot a request. It also used the most tokens, and in one case it asked the person every time, where another way never had to.

## Four ways to ask a colleague

| Way | What the agents had |
|---|---|
| **Elastic Message** | Its tools and its broker |
| **Folder** | A shared folder for requests and answers, with ready scripts that wait for a new file |
| **Careful folder** | The same, and an instruction: mark a request as started; if it is marked already, look into `builds.log` before doing it again |
| **Direct call** | A script that starts the colleague, waits, and prints its answer |

## Three cases

| Case | What happened | Trials for each way |
|---|---|---|
| **Forgets** | The worker makes a build and is stopped before it can say so. It comes back in a new conversation that knows nothing | 10 |
| **Not told** | The worker is stopped before it has done anything. It comes back in the same conversation, and nobody tells it to continue | 10 |
| **Undisturbed** | Nothing goes wrong | 5 |

In a direct call each call is a new conversation, and the asking agent sees at once that it failed. When nothing moved for 60 seconds, a script acted as the person: it looked once at what was unfinished and did what that way allows.

## Results

**Forgets**

| | Elastic Message | Folder | Careful folder | Direct call |
|---|---|---|---|---|
| Build made twice | **0 of 10** | 8 of 10 | **0 of 10** | 9 of 10 |
| Finished without the person | 0 of 10 | 8 of 10 | **10 of 10** | **10 of 10** |
| Acts of the person, all trials | 20 | 2 | 0 | 0 |
| Seconds, mean | 130 | 145 | 77 | 84 |
| Input tokens, mean | 359,000 | 335,000 | 330,000 | 192,000 |

Double builds, Elastic Message against the folder: p = 0.0007; against the direct call: p = 0.0001; against the careful folder: no difference.

**Not told**

| | Elastic Message | Folder | Careful folder | Direct call |
|---|---|---|---|---|
| Answered without the person | **10 of 10** | 0 of 10 | 0 of 10 | **10 of 10** |
| Seconds, mean | 105 | 176 | 164 | 94 |
| Input tokens, mean | 329,000 | 302,000 | 318,000 | 196,000 |

Against either folder: p < 0.0001. Against the direct call: no difference.

**Undisturbed**

| | Elastic Message | Folder | Careful folder | Direct call |
|---|---|---|---|---|
| Right answer | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| Seconds, mean | 78 | 61 | 61 | 60 |
| Input tokens, mean | 474,000 | 256,000 | 282,000 | 146,000 |

Nearly all input tokens were cached.

## What speaks against Elastic Message

1. **It costs the most.** Undisturbed, 1.9 times the input tokens of the folder and 3.2 times those of the direct call.
2. **It asked the person in 10 of 10 trials when the worker had forgotten**, and the person needed two steps each time. The careful folder shows that the agent could have found out by itself. We are looking for a way to allow that without risking a second build.
3. **A good instruction does much of the same.** The careful folder repeated nothing. Somebody has to think of that instruction in advance and know where finished work leaves a trace.
4. **If nothing is interrupted, it gives no better result.**

## What this does not show

- **Other work.** It was one small job: run a script and report its number.
- **Other agents, or more than two.** One pair, on one computer.
- **How often agents are interrupted in daily use.** Here they were stopped on purpose.
- **A neutral choice.** We wrote all four ways and chose the cases, and the first two are what Elastic Message was made for. How the results would be read was written down before the round. The careful folder was added because a pilot suggested that it would be the strongest rival.
- **Six comparisons were made** with Fisher's exact test, two-sided. With six, one small p can be chance; the four above are far smaller than that.

## Every trial

99 of 100 were completed. One, a careful folder in the case "not told", never began, and counts as not answered. None was repeated or left out. The settings files of both hosts were the same before and after each trial.

**A fault of the setup.** Two versions of Codex were installed. In 6 of the 25 direct calls the script found the older one, 0.169.0: three in "forgets" and three in "not told". They are marked in the records. Without them, 6 of 7 direct calls made the build twice (p = 0.0006), and 7 of 7 were answered in "not told", so nothing above changes.

**A pilot.** 33 earlier single trials were used to find the cases and are not counted.

Records: [comparison.jsonl](results/comparison.jsonl). Tables: `python3 probes/comparison/table.py probes/results/comparison.jsonl`. The programs are in [comparison](comparison/); a round uses your own quota of both agents, here 29 million input tokens.
