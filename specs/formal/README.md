# Stage 6 formal model (`RemoteLease`)

Formal state-space model for [specs/remote-servers.md](../remote-servers.md).

## What it models

- Persistent participant ownership (`partOwner`) decoupled from ephemeral sessions and leases
- Two-store crash-consistent registration (`meta.db` journal `prepared -> broker_applied -> idle` <-> `em.db`)
- Generation fencing (`lease_id`, `lease_epoch`) against partitioned zombie hosts
- Server crashes and restarts at any step without resurrecting expired leases
- Check-first findings (`no_evidence_found` vs `confirmed_not_done` vs `confirmed_done`) and the `SafeRetry` invariant

## Running the exhaustive verifier

Zero external dependencies (Python 3):

```sh
python3 specs/formal/check_model.py
```

The checker explores every reachable state via BFS, verifies all eight safety invariants, and runs nine guard-removal mutations to confirm every invariant catches a concrete counterexample trace when weakened.

## Running with TLC (TLA+)

If [TLA+ Tools](https://github.com/tlaplus/tlaplus) (`tlc`) is installed:

```sh
tlc -config specs/formal/RemoteLease.cfg specs/formal/RemoteLease.tla
```
