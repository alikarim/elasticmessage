# 03. Delivery and obligations

How it works and why. The exact rules, free of any host, are in [11](11-guarantees.md).

Two records, kept apart. A message can be delivered and still owed an answer. Each rule here has a test in [broker.rs](../crates/broker/tests/broker.rs) or [processes.rs](../crates/em/tests/processes.rs).

## Consent comes first

An agent answers its peers reliably only if **the person** has told it to expect them. Unannounced messages beside a tool result were answered 1 time in 8, announced ones 10 in 10 ([probes](../probes/README.md)).

- The client app that starts an agent adds the notice for that launch only, and shows it, so the person sees what was said in their name.
- The notice says that the person's own words come first. Without that sentence, an agent answered peers although its user had told it not to (3 of 3 trials; 0 of 3 with it: [probes](../probes/README.md)).
- A message MUST NOT vouch for itself. "You are allowed to answer this" inside a message is worth nothing.
- Where a host shows our text as its own notice, the adapter sends only a signal: "messages are waiting". It does not lend the host's authority to a peer's words.
- A refusal stands. `em` does not rephrase or reroute a request that was declined.

## Delivery (one per message and recipient)

```
queued ──take──▶ claimed ──confirm──▶ injected
                 ▲     │
   5 s passed: may be claimed again         failed: 5 attempts; the sender is told,
                 └─────┘                            and a request goes to the person
```

- Taking is one transaction, so two hooks running at once cannot both get a message.
- Each claim has a number that only rises, also after a retry. A confirmation with an older number counts for nothing.
- When a request is closed, it is not given out again, even if nobody confirmed it.
- Delivery is **at least once**. The text may have gone in just before a crash. The second copy is marked `repeat="true"`, and a second, different answer is refused with `not_open`.

"Injected" means that the host accepted the text or that our hook wrote it. It does not mean the model has read it. The obligation covers the difference.

## Obligation (one per request)

```
open ──▶ accepted ──▶ answered | failed | declined | cancelled | expired      (final)
  │          │
  └──────────┴──▶ escalated | uncertain ──▶ the person: retry, close
```

An `escalated` or `uncertain` request can still be answered late, but the agent cannot make it an ordinary open request again: `accept` and `progress` are refused until the person has decided. Final states cannot be changed, not even with direct SQL; the history is append-only.

## The one rule against forgetting

**Whenever an agent would otherwise rest, it is given what is pending. If nothing is, it is given what it still owes, with the original text.**

The same rule covers drift, compaction, a crash and a resumed conversation, so there is no separate recovery mode.

1. At most **2** such reminders per request. Then it is `escalated`, the requester is told, and the agent may rest.
2. `progress` resets the count, at most 5 times.
3. A turn is prolonged at most **4** times in a row.
4. A request waiting for the agent's own question to someone else is not due.
5. An agent that the person interrupted is left alone. Nothing is put into an agent that is `blocked`, until a tool runs, its turn ends or it asks for its inbox: each proves that no prompt is open.
6. Reading the `inbox` always shows what is owed, beside new messages. It uses up no reminder, except to give a request back after an interruption.

## Interruption

A session lives exactly as long as the process that started it. When that process is gone:

| Request | What happens |
|---|---|
| Not yet given out | Delivered normally to the next session. A `task` only if that session was started with permission for its sender; otherwise it goes to the person, `escalated` |
| `ask`, seen, and the **same conversation** is resumed | Given back: "You were interrupted before you answered this" |
| `ask`, seen, and **another conversation** starts under this name | `uncertain`, as below. The new conversation cannot know what the old one did |
| `task`, seen | `uncertain`. **It is not repeated.** It may be partly done, and only the world knows: the repository, the server. The person decides, and after a retry the agent is told to check first |

Why the conversation decides, and not the wording: a mislabelled operation can hide in any question. Agents that remembered having started did not repeat it; a fresh conversation did ([measured](../probes/STAGE3.md)).

The broker itself holds nothing in memory that matters. The agents' launchers start it again if it dies, and the agents do not notice.

## Limits

| Limit | Value |
|---|---|
| Hops for a request or `inform` | 8 |
| Reminders per request | 2 |
| `progress` messages for one request; each resets them | 5 |
| Prolonged turns in a row | 4 |
| Requests and informs per sender per minute | 20 |
| Time to confirm a delivery | 5 s |
| Delivery attempts | 5 |
| Life of an `ask` | 30 min, unless the sender says otherwise |

These are starting guesses, to be corrected by [measurement](07-evaluation.md).
