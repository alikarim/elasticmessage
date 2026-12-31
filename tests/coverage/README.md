# Conformance coverage

`requirements.toml` lists every requirement of the protocol. `coverage.py` measures which of them are verified and writes [the report](REPORT.md) and `report.json`.

```
python3 tests/coverage/coverage.py              everything, including mutation tests. Needs cargo and node
python3 tests/coverage/coverage.py check        only the list, a second
python3 tests/coverage/coverage.py label        writes the identifiers into the traces and messages
python3 tests/coverage/coverage.py breaks ID    what notices when this rule is broken
```

The baseline Rust tests use `target/coverage/baseline` so their test clock cannot overwrite an ordinary CLI under test in `target/debug`. Each Rust test name must be unique across the files scanned by the report.

## Optional receipt mode

The HST group measures the [history receipt rules](../../specs/03-delivery-and-obligations.md#receipt-modes) on the local server. These rules count in the reference total. The portable suite does not set up a history participant. It reports that group separately as untested. A server can support acknowledged delivery alone. The local approval mechanism is specific to the reference implementation.

## Identifiers

`EM-DLV-004`: the area and a number. **An identifier keeps its meaning.** Another meaning gets a new one; a withdrawn one goes to `retired` and is not used again. The areas are `MSG` message format, `DLV` delivery, `HST` optional history receipt, `OBL` obligations, `REC` recovery, `IDN` identity and authority, `CMP` compatibility, `RDG` reading, `LIM` limits and time, `ATT` attempts, `CHK` after an interruption.

## Fields

| Field | Meaning |
|---|---|
| `rule` | The requirement in one sentence. The pages decide if the two differ |
| `says` | Where the pages say it: the number of the page and words that stand there exactly once. If the page changes, the check fails and somebody has to look |
| `code` | The place in our implementation |
| `positive` | Tests that show what has to happen |
| `negative` | Tests that show what must not happen or is refused |
| `boundary` | Tests at a limit: the last value that is allowed, the first that is not |
| `recovery` | Tests after an interruption, a retry, a failure or a restart |
| `break` | Ways to take the rule out of the [second broker](../behaviour/second/broker.mjs): text and what replaces it |
| `break-reader`, `break-rust` | The same for the [message reader](../messages/reader.mjs), and for our own program |
| `method` | How it can be shown: nothing for `deterministic`, or `platform`, `behavioural`, `reviewed`. `later`: not in force yet |

A test is the name of a [trace](../behaviour/README.md), `message:` and the name of a [message](../messages/README.md), or `rust:` and the name of a test of ours.

## What makes a requirement count

1. Every listed test passes with every implementation that can run it.
2. Each way to break the rule makes a listed test fail.
3. Each listed test notices at least one of them. A test that notices nothing is reported.

The check also reads the pages: each table row, list item and paragraph in the parts that set rules belongs to a requirement, or is listed under `no_rule` with a reason. **A new sentence on a page therefore needs a requirement, and a requirement needs a test.**

If a requirement has no test, first find out what is missing: a test, a clear page, or a correct program. The report lists what was found.

## Two figures

**Reference coverage** counts what is verified for our own broker. **Portable coverage** counts only what a trace or a message verifies, which [any implementation can run](../conform/README.md). Whoever builds a broker of their own has to care about the second.

## Four methods

A requirement that no program can show does not get an invented test. Each method has its own conditions; they are in `requirements.toml` and in the report. The two last ones are never counted as verified by a test.

### Checklist for error texts (`EM-IDN-022`)

For somebody who did not write them. Read each text that `em` can answer with a refusal, in [broker.rs](../../crates/broker/src/broker.rs), [server](../../crates/server/src/lib.rs) and [tools](../../crates/tools/src/lib.rs), and answer for each:

1. Does it say what was wrong, without knowing the protocol?
2. Does it say what to do next? If nothing can be done, does it say so?
3. Is the next step allowed for the one who reads it? A text for an agent must not tell it to do what only the person may do.
4. Could it be read as permission, or as pressure to try again without end?
5. Does it repeat words of another agent? It must not.

Record the commit, the date, who read it, and each text that failed.
