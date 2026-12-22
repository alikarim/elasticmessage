# Messages

For whoever reads or writes `em` messages, without a broker. `cases.jsonl` holds one case per line:

| Field | Meaning |
|---|---|
| `case` | Its name |
| `rules` | The [requirements](../coverage/requirements.toml) it tests |
| `message` | The message as text, exactly as it would arrive |
| `answer` | `{"hash": …}`, the [hash](../../specs/02-protocol.md#hash) of a valid message, or `{"refused": true}` |

[`em-conform --reader "your reader"`](../conform/README.md) does all of this and names the requirements that are not kept.

Give your program the text of `message` and compare. **Do not parse and write it again before that:** some cases hold numbers that many JSON libraries silently change. For the same reason split the file at line feeds only.

Two programs here answer them, one line in, one line out: [messages.rs](../../crates/protocol/examples/messages.rs) and [reader.mjs](reader.mjs), which was written from the specification alone.
