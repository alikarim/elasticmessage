# 15. Versions and compatibility

**Four things have their own number.** Only the first concerns other implementations.

| What | Number | Where |
|---|---|---|
| The protocol | `em/0.2` | On every message and every call |
| Our program | `0.2.0`, in `Cargo.toml` | Changes with every release. The first two numbers are those of the protocol it speaks |
| Our database | `user_version` | [Evolution](02-protocol.md#evolution). Of no concern to others |
| The traces and messages | Their date | A new one shows a rule that already held. It is not a new version |

## Today: `em/0.x`

**Two programs understand each other only if their versions are equal.** `em/0.2` and `em/0.3` may differ in meaning, and guessing whether something opens a request is unsafe.

- A broker MUST refuse a call with another version with `invalid`, and its text MUST name the version it speaks. Nothing is stored.
- A gateway MUST refuse a message with another version.
- There is no negotiation. A program that speaks several versions tries the newest first.

## From `em/1.0`

| Change | Allowed in | An older program |
|---|---|---|
| A new optional field | Minor | Ignores it. Therefore the sender may not depend on it |
| A new method, error, refusal reason or limit | Minor | Refuses or does not know it. The error says so |
| A new kind or part type | Major | Refuses it |
| Another meaning, a removed field, a new duty | Major | Refuses every call |

- Programs of the same major version MUST understand each other.
- A broker MUST accept every minor version of its major, also a newer one.
- A field is marked as deprecated for at least one minor version before a major version removes it.

### When `em/1.0` comes

All of these hold. "Today" is 2026-12-21.

| # | Condition | Shown by | Today |
|---|---|---|---|
| 1 | Two brokers, developed independently | Both pass the whole suite of 4 | Partly: the second was [written from the pages alone](../probes/SECOND-BROKER.md), by the same kind of model as the first |
| 2 | Two adapters, developed independently | Each works with a broker its author did not write | No: both are ours |
| 3 | Long sessions are measured | The [evaluation](07-evaluation.md), with enough runs for its bars | No |
| 4 | **The conformance suite covers every rule** | A list with each MUST and MUST NOT of [the protocol](02-protocol.md), [the guarantees](11-guarantees.md) and [the broker page](12-broker.md), and the test that fails without it. A rule that no trace can show names another way to check it | [The list](../tests/coverage/REPORT.md) exists and is measured. Open: the rules listed there as not verified, and an automatic test of an adapter |
| 5 | **The security boundaries are written down and tested** | For each boundary: who enforces it (broker, system, host or model), the test, and what it does not stop. Somebody who did not write it has reviewed it | Partly: [Security](04-security.md) and [guarantees](11-guarantees.md#three-levels-of-trust), without an outside review |
| 6 | **Older programs keep working, tested** | Recorded calls and messages of an older minor version run against the newer broker, and newer ones against the older. The records stay in the repository and are not edited | Not needed while `0.x` refuses other versions. The suite must exist before `1.0`, or its first minor version is untested |
| 7 | Three months without a change of meaning | The list of changes below | Starts with the last such change |

**Wanted, not required:** one implementer outside this project. Nothing shows better that the pages can be understood.

## How the protocol changes

1. An issue describes the problem, with an exchange that goes wrong today.
2. The pages change first, then [the list of requirements](../tests/coverage/README.md) and the tests, then our broker. A rule counts only when a test fails without it.
3. The change is listed below.

Correcting a page so that it says what the vectors already demand is not a new version.

## Changes

| Version | Date | |
|---|---|---|
| `em/0.2` | 2026-12-21 | First version meant for others |
| `em/0.2`, corrected | 2026-12-26 | Two gaps are closed. A task that waits needs the permission of the session that gets it ([R7](11-guarantees.md#requests)), and a task that was begun is not declined ([R8](11-guarantees.md#requests)). No message or call has another form, and no recorded trace had another answer, so the version is the same |
