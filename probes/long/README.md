# The long benchmark

**Not run yet.** It waits for the quota reset. The question: **what does Elastic Message save a person, and what does it cost?**

## Assignment

A small job service: queue, retries, cancellation, keys against duplicates, crash recovery. It comes in three phases. Each phase gives each role half of what is needed; no file in the project holds the next half before the phase is finished.

| Built in | Where |
|---|---|
| Halves that must be exchanged | Attempt limit and waiting time; when a key is free again |
| A requirement that changes | Phase 2 replaces the waiting rule of phase 1. Only the implementer is told |
| A decision that needs both | The name of a new state: each knows a reason against some names, and one is left |
| An interruption | The implementer is killed while working on phase 2, then resumed |
| Compaction | Both hosts get a low limit for that launch. Whether it took place is counted, not assumed |

## Arms

| Arm | Who | How they talk |
|---|---|---|
| A `solo` | One Claude with both halves | – |
| B `relay` | Claude implements, Codex tests | A person carries each final answer to the other |
| C `em` | The same two | Elastic Message |

## Rounds

- **Every arm of a round gets the same assignment,** drawn from one seed. The record keeps the seed, the numbers drawn, and a fingerprint of the whole assignment with its hidden tests.
- **The order rotates:** each round starts with another arm. Three rounds put each arm once in each place.
- `summary.py` compares arms only inside a complete round with one fingerprint.

## Who acted

| Record | Holds |
|---|---|
| `operator` | Acts that a person would do and the script did: launches, copies, nudges, restarts. **Counts, never time** |
| `decisions` | Each `retry` or `close`: by `script` or `person`, and the seconds a person took. The script always says `retry`. This keeps a run going; it does not show what a person would decide |
| `person` | With `--person`: the measured seconds of each handoff. Otherwise empty |
| `recovery.requests` | How each request that got into trouble came out: `by_itself`, `by_scripted_act`, `by_a_person`, `unresolved` |
| `recovery.interruption` | The restart of the killed agent is itself a scripted act, in every arm |

No human time may be derived from a run without `--person`.

## Measures, never added up

| Question | Fields |
|---|---|
| Correct? | `acceptance` (20 hidden tests), `failed_tests` |
| Good tests? | `own_tests`: accept the reference, and how many of 19 known faults they reject |
| Defects on the way | `phases[].defects_left`: what the hidden tests found when a phase was called finished |
| How long? | `seconds`, `phases[].s` |
| What did it cost? | `tokens_by_class`: new input, cache read, cache write, output. Prices are applied afterwards, from the price list of that day |
| **What had to be done for the agents, and by whom?** | `operator`, `decisions`, `person` |
| Recovery | `recovery`, `escalated`, `finished` |

## Known unfairness

- Arms A and B use the hosts without a terminal, one call per turn; arm C uses their normal interfaces. This avoids typing into terminals, but part of any difference may come from it.
- Whoever carries messages in arm B sees them, and could notice an error. The script does not.
- In B only one agent works at a time. That is how a person usually does it, and part of what is measured.
- `solo` has all the facts at once. It shows the price of splitting the work, not of messaging.
- One assignment. How long it takes real agents is unknown.

## Run

```
python3 selftest.py                                  # no quota: reference and faults
python3 run.py EM WORKDIR 1 --seed 1001 --fake       # no quota: scripts play the agents
python3 run.py EM WORKDIR 1 --seed 1001 > r.jsonl    # one round, three arms. Uses your quota
python3 summary.py r.jsonl
```

First one round, to see what it costs. Then decide on the number: three rounds show only large differences.
