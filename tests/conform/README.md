# Test your implementation

One file asks your program all recorded questions and says which requirements it does not keep. It needs Python 3.9 or newer and nothing else: no Rust, no copy of this repository, no network.

```
curl -LO https://raw.githubusercontent.com/alikarim/elasticmessage/main/website/public/em-conform
python3 em-conform --driver "./my-broker"
```

| Option | Meaning |
|---|---|
| `--driver "COMMAND"` | A small program around your broker. It reads a call per line and prints the answer: [how](../behaviour/README.md) |
| `--reader "COMMAND"` | A program that reads a message per line and prints its hash, or that it refuses it: [how](../messages/README.md) |
| `--report FILE` | Where the whole result goes, as JSON. Without it `conformance.json` |
| `--only EM-DLV` | Only the requirements that begin so |
| `--verbose` | Everything, not the first few |
| `--strict` | What the pages leave open must also be as our broker does it |
| `--list` | The requirements, and how each can be tested |

It ends with 0 if nothing failed, 1 if something did, 2 if a program could not be asked or the run was invalid. A program must write one JSON answer per input line and exit successfully. Extra output, a timeout or a failed exit after the last answer invalidates the run.

## What the result says

| | |
|---|---|
| `PASS` | Every requirement of the area was tested, and none failed |
| `PARTIAL` | None failed, but some were not tested: they need processes, files, a model or a person, or no portable test exists yet. **They are open, not passed** |
| `FAIL` | At least one test failed |
| `NOT RUN` | Nothing of the area was asked |

A trace tests several rules together, so more requirements can be listed than are broken. Those of which every test failed come first.

**To look at by hand:** where several causes for a refusal apply, [any of their errors is right](../../specs/12-broker.md#which-error), and notices made at the same moment have no fixed order. A trace cannot know that, so such differences are shown and not called wrong. Of 237 brokers that were deliberately broken in one place, 235 failed and 2 were shown only here.

If our recorded answer contradicts the [specification](../../specs/12-broker.md), the specification is right. Please tell us.

## For this repository

`python3 tests/conform --driver …` runs it from the sources, `python3 tests/conform/build.py` packs the file, and `python3 tests/conform/test.py` tests that it passes and fails when it should.
