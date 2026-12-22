# hcom comparison

2026-12-21, hcom 0.7.31 (checksum verified), Claude Code 2.1.354 (Haiku 5.5), Codex 0.178.0 (low effort), macOS. Scripts: `routes.py`, `exchange.py`. Raw data: `results/routes.jsonl`, `results/exchange.jsonl`. Every trial is a fresh session; prompts are launch arguments and our scripts type nothing. All hcom trials had the person's advance notice.

## Delivery

| Receiver | State | Correct | Own work finished | Median seconds (range) |
|---|---|---|---|---|
| Claude Code | idle | 5 of 5 | – | 10 (7–12) |
| Claude Code | busy | 4 of 4 | 4 of 4 | 22 (19–22) |
| Codex | idle | 5 of 5 | – | 9 (8–10) |
| Codex | busy | 4 of 4 | 4 of 4 | 7 (5–26) |

No duplicate replies. Four earlier trials were also correct when read from hcom's event log; our checker had missed them, so they are not counted.

**Real two-way exchange: 6 of 6.** One agent asked for a total that the other could work out only with a number from the asker. Three were started by Claude, three by Codex, 18–32 s each. The helper asked back in 4 of 6; in the others the asker volunteered its number.

## Unanswered requests

| Situation | Sender told? | Receiver reminded? | Answered in the end? |
|---|---|---|---|
| Receiver ignores the request (3 Claude, 3 Codex) | 6 of 6, within 4–6 s | 0 of 6 | 0 of 6 |
| Claude stopped mid-task, then resumed (3) | 0 of 3 in the 12 s before resuming; the 2 repeats were told after it, as was the first when read from its log | 0 of 3 | **0 of 3** |

- hcom stores a one-time watch per request. It tells the **sender** once, and does not bring the request back to the receiver.
- There is no decline: intents are `request`, `inform` and `ack`.
- Compaction, read in the source and **not run**: for Claude, hcom repeats its general instructions, but not the open requests.

## Security

- **Any top-level agent can speak as the person.** `hcom send -b` sends as `bigboss`, whom agents are told to prioritise. We ran it with a launched agent's environment and it was accepted. hcom blocks it only for subagents. Authority must therefore not rest on hcom's sender name.
- **hcom writes one global file.** With default settings, launching Codex creates `~/.codex/rules/hcom.rules`, which lets Codex run hcom commands without asking. It happened in our first trial; we removed the file. `HCOM_AUTO_APPROVE=0` prevents it.
- Its other hooks are passed per launch. State stays in `HCOM_DIR`.
- To wake an idle Codex it types `<hcom>` and Enter, after checking for approval prompts and unsent text.

## Isolation

Separate configuration folders were not used. Codex reports "Not logged in" in one. Claude Code reported a login whose source we could not identify, so we left it alone. Settings, hooks, permissions, credentials and trust files are identical before and after. `~/.claude.json` changed, as it does with every session; the test folders in it carry no trust and no allowed tools. Session transcripts remain.

## Route and consent, controlled

Same message, same task, busy Claude Code, one route per session:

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
| Claude busy, question in the person's own prompt | 238,000 | 830 |
| Claude busy, our tool hook with notice | 198,000 | 930 |
| Claude busy, hcom | 287,000 | 1,130 |
| Codex busy, hcom | 155,000 | 260 |

hcom's replies are real commands, while our probe only wrote a line, so the last step is not equal.

## Decision

The first recommendation here was to extend hcom. **The owner decided against it on 2026-12-21:** Elastic Message is built natively, with no dependency to replace later. hcom stays a benchmark. The gap it showed, an interrupted request that came back 0 of 3 times, is the first thing the native version has to close: [NATIVE.md](NATIVE.md).

Not shown: long sessions, compaction, larger models, permission prompts, hard questions, many agents.
