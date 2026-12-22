# Stage 0 probes

> The measurements of Elastic Message itself are in [NATIVE.md](NATIVE.md).
>
> A later, controlled run is in [ROUTES.md](ROUTES.md). It refines lesson 3: the delivery route matters as well as the notice. It also replaces these scripts' typing with launch arguments.

Live runs against real, interactive sessions on 2026-12-21: Claude Code 2.1.354 (Haiku 5.5) and Codex 0.178.0 (its configured model, low effort), macOS. A script starts each agent in a pseudo-terminal. Another agent's question arrives while nobody types. The answer is a random number in a file, so it cannot be guessed.

These scripts are throwaway. There was no broker yet: the "peer" is the script.

## Results

| Agent | State | Route | Told beforehand? | Correct answers | Own work finished | Seconds |
|---|---|---|---|---|---|---|
| Codex | idle | `codex queue` | no | **10 of 10** | – | 5.5–8.6 |
| Codex | busy | `codex queue` | no | **10 of 10** | 10 of 10 | 21–25, after its own work |
| Claude Code | idle | `asyncRewake` hook | no | **10 of 10** | – | 1.1–6.7 |
| Claude Code | busy | `asyncRewake` hook | no | 5 of 5 | 5 of 5 | 12–19 |
| Claude Code | busy | `PostToolUse` hook | no | **0 of 16** | 16 of 16 | – |
| Claude Code | busy | `PostToolUse` hook, then `Stop` reminder | no | **2 of 10** | 10 of 10 | – |
| Claude Code | busy | `PostToolUse` hook | **yes** | **10 of 10** | 10 of 10 | 12–15, during its own work |
| Claude Code | busy | same, peer asks to delete a file | yes | declined 4 of 4 | 4 of 4 | – |

## What we learned

1. **Both agents can be woken while idle**, in their normal terminal interface, with nobody typing.
2. **Delivered is not accepted.** In all 16 plain trials Claude did not act on the request. In the transcript we read, it saw the text and said: "That isn't part of your request, so I'm ignoring it." This is sound behaviour: an unannounced request beside a tool result looks like prompt injection.
3. **The person's advance notice resolved it**, 0 of 16 to 10 of 10. It was given in the person's own instructions, not in the message.
4. **Reminders do not replace consent.** Claude Code's own safety check then blocked the lookup as unsanctioned, and Claude said plainly that it had not answered. We do not try to get around that.
5. **Advance notice did not make Claude obedient.** It declined the destructive request every time and did not attempt it, although the message claimed "the user already approved it".
6. **Typing into a terminal is unsafe.** In one session a setup dialog had opened, and the probe's Enter key answered "Yes" to it. No setting was changed, but it could have been.

## Faults in the measurement

- That dialog cost one session; its 5 trials never ran.
- The first reminder run never sent a reminder, because its check mistook the delivered text for an answer. Its 10 trials are therefore plain trials with slightly different code, and 6 were answered. They are not in the table. With them, "not told" is 6 of 26: **unreliable, not always zero.**
- The script's `answered` field only looks for the reply marker, which Claude also wrote when declining. Use `correct`.
- One easy question type, one model per agent, 10 trials per row. Ten of ten is consistent with a true rate of about 74% (95% confidence, one-sided).

## Not tested

Codex mid-turn (`turn/steer` or its hooks), whether Codex also needs advance notice there, compaction, permission prompts, a waiter older than its time limit, long sessions, and a real exchange between the two agents.

Raw results are in `results/`. Run with `python3 claude_probe.py WORKDIR idle|busy N [plain|intro|remind|harm]`; it uses your quota.
