# Stage 6 formal model (`RemoteLease`)

Formal state-space model for [specs/remote-servers.md](../remote-servers.md).

## What it models

- Persistent participant ownership (`partOwner`) decoupled from ephemeral sessions and leases
- Two-store crash-consistent registration (`meta.db` journal `prepared -> broker_applied -> idle` <-> `em.db`)
- Strict half-open lease deadlines (`now < leaseExpires`; expired at `now >= leaseExpires`)
- Generation fencing (`lease_id`, `lease_epoch`) against partitioned zombie hosts
- Server crashes and restarts with both known monotonic downtime and uncertain downtime (fail-closed eviction)
- Independent in-flight external execution (`inFlight`, `externalEffects`) that outlives host termination (`SessionEnd` / `HostSilentCrash`)
- Check-first findings (`no_evidence_found` vs `confirmed_not_done` vs `confirmed_done`) and the `SafeRetry` invariant (`NoPriorEffect /\ NoOutstandingExecution`)

All eight safety invariants are purely state-derived (zero violation-flag booleans).

## Running the exhaustive verifier

Zero external dependencies (Python 3):

```sh
python3 specs/formal/check_model.py
```

The checker explores every reachable state via BFS, verifies all eight state-derived safety invariants, and runs twelve genuine guard-removal mutations (weakening or deleting one guard at a time without injecting flags) to confirm every guard protects a real invariant with a minimal counterexample trace.

## Running with TLC (TLA+)

If [TLA+ Tools](https://github.com/tlaplus/tlaplus) (`tlc`) is installed:

```sh
tlc -config specs/formal/RemoteLease.cfg specs/formal/RemoteLease.tla
```
