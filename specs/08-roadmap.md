# 08. Roadmap

Each stage ends with a measurement. If a stage misses its bar, the cause becomes the next piece of work before moving on.

| Stage | Build | State |
|---|---|---|
| **0. Probe** | Throwaway scripts | Done: [probes](../probes/README.md) |
| **1. Delivery routes** | Nothing | Done: [ROUTES.md](../probes/ROUTES.md) |
| **2. Native core** | Broker, tools, Claude Code and Codex adapters, obligations, recovery | Built; first measurements in [NATIVE.md](../probes/NATIVE.md) |
| **3. Measure properly** | Nothing | First part done: [STAGE3.md](../probes/STAGE3.md). Then [hardening without a model](../probes/HARDENING.md) and a [second broker from the specification](../probes/SECOND-BROKER.md). Prepared: the [long benchmark](../probes/long/README.md), privacy, compaction. Left after them: larger models, enough trials for the bars of [07](07-evaluation.md) |
| **4. More agents** | `agy`, Kiro, Linux | Not started |
| **5. A screen** | First a [view](13-view.md) that only shows; chat and decisions later | Built by a separate application, which is not part of this project. Chat and decisions not started |
| **6. Reach** | Other protocols, other machines | Not started; needs a design for identity between machines |

Stages 4 and 6 wait for the result of stage 3. The view does not change the protocol and may come earlier.

## Next: an implementation by somebody else

Both brokers so far come from this project, so they can share a misunderstanding. The next milestone is a compatible client or broker by a person who had no part in it.

| Criterion | Target |
|---|---|
| Source code of our programs | Not needed |
| Private help from us | None |
| [Portable conformance tests](../tests/conform/README.md) that fail | 0. What the tests cannot check is listed, not counted as passed |
| Places where the pages left a doubt | Each one recorded in a public issue, and the page corrected |
| Language | Preferably neither Rust nor JavaScript |

This is not the same as an independent review, in which somebody else reads the specification, the security model and the code. The project needs both, and has neither yet.
