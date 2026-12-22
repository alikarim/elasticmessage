# Conformance coverage

`requirements.toml` lists every requirement of the protocol. `coverage.py` measures which of them are verified and writes [the report](REPORT.md) and `report.json`.

```
python3 tests/coverage/coverage.py              everything, one to three minutes. Needs cargo and node
python3 tests/coverage/coverage.py check        only the list, a second
python3 tests/coverage/coverage.py label        writes the identifiers into the traces and messages
python3 tests/coverage/coverage.py breaks ID    what notices when this rule is broken
```

## Identifiers

`EM-DLV-004`: the area and a number. **An identifier keeps its meaning.** Another meaning gets a new one; a withdrawn one goes to `retired` and is not used again. The areas are `MSG` message format, `DLV` delivery, `OBL` obligations, `REC` recovery, `IDN` identity and authority, `CMP` compatibility, `RDG` reading.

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
| `depends` | `model`: no program can show it. `person`: judged by reading. `later`: not in force yet |

A test is the name of a [trace](../behaviour/README.md), `message:` and the name of a [message](../messages/README.md), or `rust:` and the name of a test of ours.

## What makes a requirement count

1. Every listed test passes with every implementation that can run it.
2. Each way to break the rule makes a listed test fail.
3. Each listed test notices at least one of them. A test that notices nothing is reported.

The check also reads the pages: each table row, list item and paragraph in the parts that set rules belongs to a requirement, or is listed under `no_rule` with a reason. **A new sentence on a page therefore needs a requirement, and a requirement needs a test.**

If a requirement has no test, first find out what is missing: a test, a clear page, or a correct program. The report lists what was found.
