# 15. Versions and compatibility

**Four things have their own number.** Only the first concerns other implementations.

| What | Number | Where |
|---|---|---|
| The protocol | `em/0.2` | On every message and every call |
| Our program | `0.2.0`, in `Cargo.toml` | Changes with every release. The first two numbers are those of the protocol it speaks |
| Our database | `user_version` | [Evolution](02-protocol.md#evolution). Of no concern to others |
| The behaviour vectors | Their date | A new vector shows a rule that already held. It is not a new version |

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

`em/1.0` comes when three things are true: two brokers and two adapters exist that we did not write together, long sessions have been [measured](07-evaluation.md), and the version before it went three months without a change of meaning.

## How the protocol changes

1. An issue describes the problem, with an exchange that goes wrong today.
2. The pages change first, then the vectors, then our broker. A rule counts only when a test fails without it.
3. The change is listed below.

Correcting a page so that it says what the vectors already demand is not a new version.

## Changes

| Version | Date | |
|---|---|---|
| `em/0.2` | 2026-12-21 | First version meant for others |
