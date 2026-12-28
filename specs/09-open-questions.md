# 09. Open questions

## Answered

| # | Answer | Evidence |
|---|---|---|
| Q1 | **Yes.** An open, idle Codex terminal picks up `codex queue`. While busy, it does so after its current work | 20 of 20, [probes](../probes/README.md) |
| Q2 | **Yes, for short waits.** An idle Claude Code session is woken by `asyncRewake`. How long a waiter may live is still open | 10 of 10 |
| Q3 | **Avoided.** Agents act through MCP tools, which the hosts run outside their command sandbox | [NATIVE.md](../probes/NATIVE.md) |
| Q8 | **Yes.** A request outlives real compaction | 4 of 4, [STAGE3.md](../probes/STAGE3.md) |
| Q7 | **Yes.** `turn/steer` on Codex's app-server, with the notice | same |
| Q5 | **Yes.** A background command that ends wakes an idle `agy` | Its [adapter](adapters/agy.md) uses this |

## Still to test

| # | Question | Why it matters |
|---|---|---|
| Q2b | What happens when a Claude Code waiter reaches its time limit (one day)? | An idle session may become unreachable until its next turn |
| Q10 | Does a full ring of dependent questions resolve with real agents? | Agents have taken a shortcut both times |
| Q11 | From what size of assignment does talking pay for its tokens? | It did not in a small one |
| Q12 | Does an agent repeat an operation after compaction made it forget? | Conversation identity does not cover it: [gap N2](11-guarantees.md#not-guaranteed). If it is measured, the hosts do report compaction |
| Q13 | Do ordinary answers disclose private facts, and do refusal codes make agents refuse more or explain elsewhere? | Only refusals are limited |
| Q9 | Does a Codex conversation changed with `/new` keep receiving? | The adapter follows the first conversation only |
| Q14 | Does a [brief](05-interfaces.md#what-an-agent-is-there-for) keep an agent on its goal over a long time? Does it arrive with real Claude Code, Antigravity and Pi as it does with Codex? | It costs tokens in every turn |
| Q4 | Does Kiro's V3 `Stop` hook really continue on `{"decision":"block"}`? | Decides its adapter |

## Decided

| # | Decision | Answer |
|---|---|---|
| D1 | Build on an existing messaging tool, or natively | **Natively.** A request has to come back after an interruption, authority must not rest on a name that a message carries, and a protocol must not depend on one program |
| D2 | Language | Rust |
| D5 | Who may give tasks? | Only agents the person names at launch |
| D6 | May the broker resume an ended session? | No. The person does, with `--resume` |
| D9 | How does the broker know who is calling? | From the operating system, not from a token |
| D3 | License | Apache-2.0, for the protocol and everything of ours here: anyone may implement it, and it includes a patent grant |
| D11 | May an interrupted question be given to another conversation? | Only after the person's `em retry` |

## To decide

| # | Decision | Proposal |
|---|---|---|
| D4 | Command name | `em`; check that it is free |
| D7 | How are agents on other machines authenticated? | Not designed. Needed before any network use |
| D8 | May an agent pay for a remote service (x402)? | Not now. See [translation](protocols/translation.md#payments-x402) |
| D10 | How long are messages kept? | Nothing is deleted yet. See [below](#d10-how-long-messages-are-kept) |
| D12 | Should a `task` have a time limit? | Only if the sender sets one: [three limits](03-delivery-and-obligations.md#limits-that-the-sender-sets), each optional. None stops running work |

## D10: how long messages are kept

**Measured.** About 0.9 KB per short message, 1.1 KB with 400 characters of text; the text and its fields are two thirds of it. A thousand messages a day make 1 MB a day. Speed does not depend on history. Deleting 6,600 messages took 52 ms on a scratch store, and the space is reused without further work.

So neither disk nor speed asks for deletion. **Privacy does:** every message stays readable as plain text.

**What still looks back at old messages**

| Rule | Needs | If it is deleted |
|---|---|---|
| Same `id` twice is one message | The old message | A very late repeat becomes a new message |
| An answer sent twice is one answer | The old request | It is refused with `not_open`; harmless |
| `reply_to`, hops, thread | The parent | The message is refused |
| Reminders, retry, waiting | Open requests | **Must not be deleted** |

**Proposal, not built.** The unit is a whole thread. It may go when none of its requests is open or waits for the person, nothing in it is undelivered, and its last message is older than 30 days. The person can delete a thread at once. Both need the rule "messages are never deleted" to become "only whole closed threads are", so the specification has to change first.
