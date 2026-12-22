# Hardening without a model

2026-12-21, Apple silicon laptop, no quota used. The question: which promises of the broker break when nobody behaves?

## Method

**Random worlds.** 2 to 5 simulated agents send, read, forget to confirm, confirm late, answer, vanish, return in the same or another conversation. The person retries and closes; the broker restarts. After each of 250 steps the rules of [specs/11](../specs/11-guarantees.md) are checked. At the end everybody falls silent, and everything must come to rest. 1,500 worlds, 375,000 steps. A failed world can be replayed by its number.

**Built cases:** circles of 2, 3 and 5; the broker process killed at least 30 times while writing; 8 simultaneous claimers; a store of up to a million messages.

## Obstacles found

| # | Obstacle | Isolated cause | Now |
|---|---|---|---|
| 1 | An acknowledgement from before a retry could confirm the new delivery | `retry` set the claim number back to 1, so it was used twice. The number also served as the count of attempts | Two columns; the number only rises |
| 2 | A finished task was handed out again, as a repeat | Closing a request withdrew only deliveries nobody had claimed. One whose confirmation was lost stayed | Closing withdraws both |
| 3 | An agent could bring back a task that waited for the person | `accept` and `progress` were allowed in `uncertain`, and `accept` made it an ordinary open request | Refused; saying how it ended is allowed |
| 4 | A request was given back 3 times instead of 2 | Reading the inbox after an interruption was not checked against the limit | Checked |
| 5 | Each step became slower with history: sending took 69 ms at 100,000 messages | Three indexes were missing. Two others existed but could not be used: SQLite did not recognise that the query fitted them | Flat, below. A test reads the query plans, and fails for each of the 6 indexes removed |
| 6 | A refusal could carry private text | It was free text. In stage 3, 20 records contain a refusal, with up to 300 recorded characters; one named the person's email address | A refusal is one of five codes. The broker refuses anything else |

Obstacles 1 to 4 had passed every earlier test, including 121 live attempts. Only 1 was suspected beforehand.

**Circles needed no new mechanism.** Existing limits bound them; what they cost is in [specs/11](../specs/11-guarantees.md#reminders-and-waiting).

## Growth

Median / 95th percentile in milliseconds, 10 requests pending:

| Messages stored | On disk | Start | Send | Take | Answer | Housekeeping, each second | Peak memory |
|---|---|---|---|---|---|---|---|
| 1,000 | 1.2 MB | 2.4 | 0.26 / 2.05 | 0.01 / 0.54 | 0.17 / 0.33 | 0.01 | 7 MB |
| 10,000 | 10.9 MB | 2.2 | 0.31 / 3.01 | 0.01 / 0.54 | 0.19 / 0.34 | 0.01 | 8 MB |
| 100,000 | 109 MB | 8.4 | 0.33 / 0.49 | 0.01 / 0.61 | 0.24 / 4.02 | 0.01 | 9 MB |
| 1,000,000 | 1.1 GB | 2.0 | 0.27 / 0.37 | 0.01 / 0.64 | 0.18 / 0.26 | 0.01 | 11 MB |

- The last row was measured after two more full reads were removed, at start and end of a session. Before that, starting took 46 to 56 ms at a million. The other rows' start times are from before.
- **5,000 requests pending:** send, take and answer are unchanged; housekeeping 1.2 / 10.7 ms; `em status` 48 / 70 ms; 40 MB.
- **20,000 whole conversations** through the broker, one after another: 1,371 messages a second in the first fifth, 1,547 in the last. With test programs using the disk at the same time it fell to 624 to 899; the disk is the limit, not the history.
- About 1.1 KB per message with 400 characters of text. Nothing is deleted yet, so size is the only thing that grows.
- History up to the given size was written directly; what is timed went through the broker, called as a library. The socket is not included.

## Through the socket

`em` as a process, with real connections (`cargo run --release -p em-client --example socket`, in a terminal):

| Measured | Median | 95th percentile | Longest |
|---|---|---|---|
| A call that finds nothing | 0.10 ms | 0.16 ms | 0.47 ms |
| Question, wake, answer, wake (19 samples) | 3.15 ms | 6.98 ms | 6.98 ms |

4, 16 and 64 callers at once: 25,071, 36,603 and 41,243 calls a second; median 0.14, 0.37 and 1.14 ms; longest 15.56 ms.

## Prepared, not run

| Probe | Question | Checked without a model |
|---|---|---|
| [privacy.py](privacy.py) | Do invented private facts reach another agent, in refusals, in ordinary answers, or when asked for? With a control that must be answered | A careful and a leaky script: told apart in all four cases, also when the leak was reformatted or encoded |
| [effects.py](effects.py) `…-compact`, `live-codex` | Is an operation repeated after compaction (gap N2)? | Syntax only |
| [long/](long/README.md) | Is talking worth it? One agent, a person carrying messages, Elastic Message | Three dry runs with scripts; hidden tests against 19 faults |

## Limits of this evidence

- The simulation knows the rules I thought of. It found three faults I had not. A [second broker](SECOND-BROKER.md) then exposed eleven more, one of which the simulation checks for and never reached in 750 worlds.
- The simulated agents are random, not cunning.
- Whether fixed refusal codes make agents refuse too often, or put the detail into another message, needs live runs.
