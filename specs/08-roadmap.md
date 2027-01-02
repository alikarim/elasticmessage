# 08. Roadmap

Each stage ends with a measurement. If a stage misses its bar, the cause becomes the next piece of work before moving on.

| Stage | Build | State |
|---|---|---|
| **0. Probe** | Throwaway scripts | Done: [probes](../probes/README.md) |
| **1. Delivery routes** | Nothing | Done: [ROUTES.md](../probes/ROUTES.md) |
| **2. Native core** | Broker, tools, Claude Code and Codex adapters, obligations, recovery | Built; first measurements in [NATIVE.md](../probes/NATIVE.md) |
| **3. Measure properly** | Nothing | First part done: [STAGE3.md](../probes/STAGE3.md). Then [hardening without a model](../probes/HARDENING.md) and a [second broker from the specification](../probes/SECOND-BROKER.md). Prepared: the [long benchmark](../probes/long/README.md), privacy, compaction. Left after them: larger models, enough trials for the bars of [07](07-evaluation.md) |
| **4. More agents** | Antigravity (`agy`), Pi, Kiro, Linux | Antigravity and Pi are [built](adapters/README.md). The broker runs on Linux; the adapters were not tried there with live agents. Kiro not started |
| **5. A screen** | [View](13-view.md), messaging and decisions | [Sona](https://github.com/alikarim/sona-ide) shows conversations and lets the person compose messages through a participant. Retry and close remain terminal decisions |
| **6. Cross-machine communication** | [Remote servers](remote-servers.md), other protocols, other machines | The [loopback library](../crates/remote/README.md) implements single-room leases, fencing, a crash journal and operation replay through Stage 6.4. Multi-room service and restored-work quarantine remain open. Messages were [translated and carried](10-conformance.md) through other protocols in tests only |

The rest of stage 4, and stage 6, wait for the result of stage 3. The optional [Reach descriptor](local-observers.md#reach) helps a local supervisor identify a participant on the same computer. It provides no network transport.

## Next: an implementation by somebody else

Both brokers so far come from this project, so they can share a misunderstanding. The next milestone is a compatible client or broker by a person who had no part in it.

**For both**

| Criterion | Target |
|---|---|
| Source code of our programs | Not needed |
| Private help from us | None |
| Places where the pages left a doubt | Each one recorded in a public issue, and the page corrected |
| Language | Preferably neither Rust nor JavaScript |

**A broker**

| Criterion | Target |
|---|---|
| [Broker traces](../tests/behaviour/README.md) and [message cases](../tests/messages/README.md) that fail in `em-conform` | 0. What it cannot test is listed, not counted as passed |
| Two clients that did not come with it | Exchange a question and its answer through it |

**A client**

| Criterion | Target |
|---|---|
| [Message cases](../tests/messages/README.md) that fail with `em-conform --reader` | 0 |
| A question to another participant, through our broker, unchanged | Asked, answered, and closed |
| A task it does not want | Declined, and the requester is told |
| A message it has taken | Confirmed only after it was handed over |
| The client stops with a request open, and comes back | It shows the request again and closes it |

`em-conform` does not test clients. Until it does, the evidence is a published record of these exchanges that somebody else can repeat.

This is not the same as an independent review, in which somebody else reads the specification, the security model and the code. The project needs both, and has neither yet.
