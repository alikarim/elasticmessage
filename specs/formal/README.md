# Stage 6 formal model (`RemoteLease`)

Formal state-space model for [specs/remote-servers.md](../remote-servers.md).

## What it models

- Persistent participant ownership (`partOwner`) decoupled from ephemeral sessions and leases
- Two-store open with a reserved epoch, a broker witness and closed admission during recovery. An unapplied reservation is consumed. A proven open retains its epoch and original deadline until the restart rules run.
- Strict half-open lease deadlines (`now < leaseExpires`; expired at `now >= leaseExpires`)
- Parameterized `RestartGrace` extending live leases across known-downtime restarts (`EvictionTtl = 3`, `RestartGrace = 2`)
- Strictly monotonic physical time (`Prop_MonotonicClocks`) with offset-bounded unknown-downtime jumps
- Independent authorization observer (`AuthorizedContract`) decoupled from the enforcement predicate (`ValidActive`)
- Independent unknown-downtime eviction postcondition covering both `online` and `disconnected` leases
- Independent in-flight external execution (`inFlight`, `externalEffects`) outliving host termination (`SessionEnd` / `HostSilentCrash`)
- Check-first findings (`no_evidence_found` vs `confirmed_not_done` vs `confirmed_done`) and `SafeRetry` temporal ordering (`NoPriorEffect` established after `NoOutstandingExecution`)

## Running the exhaustive verifier

Zero external dependencies (Python 3):

```sh
python3 specs/formal/check_model.py
```

The checker explores all reachable states within the configured bounds. It verifies eight state invariants, monotonic clocks and `Prop_Recovery`, and confirms that restart grace extends live leases. Its 19 named fault mutations include discarding a broker witness, ignoring unknown downtime after a broker-applied open and forgetting that uncertainty on a second crash.

`FinishRecovery` checks the pending owner and epoch against the broker. A repeat crash preserves the first recovery cut. Unknown downtime stays in effect until the recovered epoch is evicted. A known restart grants grace only to strictly unexpired leases. This abstraction models the open and authority boundary. [Process-exit tests](../../crates/remote/src/tests/network/leases/journal/crashes.rs) exercise concrete database phases, receipt payloads and partial expiry batches.

## Running with TLC (TLA+)

If [TLA+ Tools](https://github.com/tlaplus/tlaplus) (`tlc`) is installed:

```sh
tlc -config specs/formal/RemoteLease.cfg specs/formal/RemoteLease.tla
tlc -config specs/formal/Restore.cfg specs/formal/RemoteLease.tla
```

## Bounded restore configuration

The [second configuration](Restore.cfg) explores one backup, two generations, two crashes, a queued or claimed task and an independent old worker. The original configuration still exercises lease restart. The Python command above runs both.

The restore search reaches 627 distinct states and 1,570 transitions. TLC includes the initial state in its 1,571 generated states. The Python search also checks successful resume and retry from both origins and catches 15 restore mutations. They cover premature publication, inherited authority, stale review, mixed slots, loss of the index or restore identity, premature timeout processing and rollback of external work.

These finite checks model the ordering guarantees. The [process-exit tests](../../crates/remote/src/tests/network/leases/journal/managed/restore.rs) exercise the actual catalog, SQLite files and listener. Filesystem power loss and rollback of the trusted control store remain outside the model.
