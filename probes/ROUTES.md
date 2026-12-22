# Delivery route and consent

2026-12-21, Claude Code 2.1.354 (Haiku 5.5), macOS. Script: `routes.py`. Raw data: `results/routes.jsonl`. Every trial is a fresh session; prompts are launch arguments and the script types nothing. It refines what the [first probes](README.md) found.

Same message, same task, Claude Code busy with its own work, one route per session. "Notice" means that the person's own instructions said beforehand that messages from other agents may arrive.

| Route | No notice | Notice given |
|---|---|---|
| `PostToolUse` hook | 1 of 8 | **10 of 10** |
| `asyncRewake` hook | **8 of 10** | 3 of 8 |

Own work was finished in all 36. Four further trials hit the time limit and are missing; unanswered trials take longest, so those cells may be slightly flattering.

- The route matters as much as the notice, and the two interact.
- Claude Code wraps an `asyncRewake` message as a `<system-reminder>` reading "Stop hook blocking error". So the 8 of 10 may come from **borrowed host authority**, not consent. We should not build on that.
- With notice, that wrapper does not match what the person described. One refusal said the message arrived "inside a tool result rather than through the peer channel". This explanation is a hypothesis.
- Practical rule: use the tool hook while busy, and `asyncRewake` only when idle. Idle with notice is untested.

## Cost

Median per session, including start-up and the agent's own work. Input is mostly cached.

| Case | Input tokens | Output tokens |
|---|---|---|
| The question is in the person's own prompt | 238,000 | 830 |
| Tool hook with notice | 198,000 | 930 |

Not shown: long sessions, compaction, larger models, permission prompts, hard questions, many agents.
