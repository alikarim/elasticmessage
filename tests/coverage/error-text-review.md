# EM-IDN-022 review preparation

Codex inspected the refusal paths in the broker, server and tools on 2026-12-29
against the checklist in README.md, starting from 5b1e42c. This is a preliminary
code review. The acceptance criterion calls for an independent person to review
the final commit. The report leaves this item open.

| Path | Issue found | Change |
|---|---|---|
| Broker decision about stale findings | The error repeated a peer's free text, which could contain terminal control characters. | Return a count and direct the operator to the status view. The decision still fails. |
| Progress after the limit | The old suggestion to decline could be invalid after starting. | Ask for an outcome when known and stop progress notes. |
| Check on an uninterrupted request | The answer could encourage acting on the request again. | Reject the check, prohibit restarting and request a state check. |
| Finding key already used | The caller could mistake a repeat for new work. | A fresh key applies only to a distinct finding. |
| Unknown method or tool | No recovery step. | Check the method name or use tools/list. |
| Self-addressed message or missing parent | No correction suggested. | Select a different participant or verify the message ID. |

Run the broker check tests for the conflict case. Review the full set of messages
and record the person, final revision, date and remaining failures before
changing the review status.
