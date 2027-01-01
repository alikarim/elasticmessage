# Stage 6 formal model (`RemoteLease`)

Formal state-space model for [specs/remote-servers.md](../remote-servers.md).

## What it models

- Persistent participant ownership (`partOwner`) decoupled from ephemeral sessions and leases
- Two-store crash-consistent registration (`meta.db` journal `prepared -> broker_applied -> idle` <-> `em.db`)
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

The checker explores every reachable state via BFS, verifies all eight safety invariants and strict clock monotonicity on every transition, confirms restart grace genuinely extends live leases, and runs 16 named fault mutations (including shared-predicate weakening, disconnected unknown-downtime retention, older-attempt completion, and a 3-epoch stale-finding check).

## Running with TLC (TLA+)

If [TLA+ Tools](https://github.com/tlaplus/tlaplus) (`tlc`) is installed:

```sh
tlc -config specs/formal/RemoteLease.cfg specs/formal/RemoteLease.tla
```
