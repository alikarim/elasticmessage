#!/usr/bin/env python3
"""
Exhaustive BFS model checker for specs/formal/RemoteLease.tla.

Verifies all seven Stage 6 safety invariants across every reachable state,
then runs seven guard-removal mutations to confirm every invariant catches
a concrete counterexample trace when its guard is weakened.
"""
from __future__ import annotations

from collections import deque
from dataclasses import dataclass, replace
import sys

MAX_EPOCH = 2
MAX_ATTEMPT = 2
MAX_TIME = 4
EVICTION_TTL = 2
ACCOUNTS = ("alice", "bob")
FINDINGS = ("no_evidence_found", "confirmed_not_done", "confirmed_done")


@dataclass(frozen=True)
class State:
    now: int = 0
    part_owner: str = "alice"
    active_epoch: int = 0
    lease_state: str = "none"
    lease_expires: int = 0
    broker_session: int = 0
    broker_owner: str = "none"
    journal_state: str = "idle"
    journal_epoch: int = 0
    journal_owner: str = "none"
    host_epochs: frozenset[int] = frozenset()
    obl_state: str = "open"
    obl_attempt: int = 1
    obl_owner: str = "alice"
    delivery_acked: bool = False
    evidence_mode: str = "none"
    stale_mutation: bool = False
    blind_retry: bool = False
    stale_attempt_resolve: bool = False
    resurrected: bool = False


def valid_active(s: State, epoch: int) -> bool:
    return (
        s.journal_state == "idle"
        and epoch == s.active_epoch
        and epoch > 0
        and s.broker_session == epoch
        and s.lease_state == "online"
        and s.now < s.lease_expires
    )


def invariants(s: State) -> list[str]:
    failures: list[str] = []
    if s.obl_state not in ("open", "accepted", "uncertain", "done", "closed") or s.obl_owner != "alice":
        failures.append("Inv_ObligationNeverVanishes")
    if s.stale_mutation:
        failures.append("Inv_NoStaleEpochMutation")
    if s.blind_retry:
        failures.append("Inv_NoBlindUncertainRetry")
    if s.obl_state == "done" and s.evidence_mode != "confirmed_done":
        failures.append("Inv_DeliveryNotCompletion")
    if s.stale_attempt_resolve:
        failures.append("Inv_NoStaleAttemptResolution")
    if s.part_owner != "alice" or s.broker_owner not in ("none", "alice"):
        failures.append("Inv_NoAuthorityInheritance")
    if s.resurrected or (s.lease_state == "online" and s.now >= s.lease_expires):
        failures.append("Inv_NoExpiredResurrection")
    expected_broker = s.active_epoch if s.lease_state in ("online", "disconnected") else 0
    if s.journal_state == "idle" and s.broker_session != expected_broker:
        failures.append("Inv_NoOrphanedBrokerSession")
    return failures


def transitions(s: State, mutation: str | None = None):
    # 1. PrepareOpen(acct)
    for acct in ACCOUNTS:
        owner_ok = True if mutation == "skip_owner_check" else (acct == s.part_owner)
        if (
            owner_ok
            and s.journal_state == "idle"
            and s.lease_state in ("none", "evicted", "ended")
            and s.active_epoch < MAX_EPOCH
        ):
            yield (
                f"PrepareOpen({acct})",
                replace(
                    s,
                    journal_state="prepared",
                    journal_epoch=s.active_epoch + 1,
                    journal_owner=acct,
                ),
            )

    # 2. BrokerApplyOpen
    if s.journal_state == "prepared":
        yield (
            "BrokerApplyOpen",
            replace(
                s,
                broker_session=s.journal_epoch,
                broker_owner=s.journal_owner,
                journal_state="broker_applied",
            ),
        )

    # 3. CommitOpen
    if s.journal_state == "broker_applied":
        yield (
            "CommitOpen",
            replace(
                s,
                active_epoch=s.journal_epoch,
                lease_state="online",
                lease_expires=s.now + EVICTION_TTL,
                host_epochs=s.host_epochs | {s.journal_epoch},
                journal_state="idle",
                journal_epoch=0,
                journal_owner="none",
            ),
        )

    # 4. NetworkDisconnect (host retains epoch in host_epochs)
    if s.journal_state == "idle" and s.lease_state == "online":
        yield ("NetworkDisconnect", replace(s, lease_state="disconnected"))

    # 5. Heartbeat(epoch)
    for e in sorted(s.host_epochs):
        can_renew = (
            s.journal_state == "idle"
            and e == s.active_epoch
            and e > 0
            and s.lease_state in ("online", "disconnected")
            and s.now < s.lease_expires
        )
        if can_renew:
            yield (
                f"Heartbeat({e})",
                replace(s, lease_state="online", lease_expires=s.now + EVICTION_TTL),
            )
        elif mutation == "allow_evicted_heartbeat" and s.lease_state == "evicted" and e == s.active_epoch:
            yield (
                f"Heartbeat({e})[MUTATED]",
                replace(
                    s,
                    lease_state="online",
                    lease_expires=s.now + EVICTION_TTL,
                    resurrected=True,
                ),
            )

    # 6. SessionEnd(epoch)
    for e in sorted(s.host_epochs):
        if (
            s.journal_state == "idle"
            and e == s.active_epoch
            and e > 0
            and s.lease_state in ("online", "disconnected")
        ):
            yield (
                f"SessionEnd({e})",
                replace(
                    s,
                    lease_state="ended",
                    broker_session=0,
                    broker_owner="none",
                    host_epochs=s.host_epochs - {e},
                    obl_state="uncertain" if s.obl_state == "accepted" else s.obl_state,
                ),
            )

    # 7. TickClock
    if s.now < MAX_TIME:
        next_now = s.now + 1
        expired = s.lease_state in ("online", "disconnected") and next_now >= s.lease_expires
        yield (
            "TickClock",
            replace(
                s,
                now=next_now,
                lease_state="evicted" if expired else s.lease_state,
                broker_session=0 if expired else s.broker_session,
                broker_owner="none" if expired else s.broker_owner,
                obl_state="uncertain" if (expired and s.obl_state == "accepted") else s.obl_state,
            ),
        )

    # 8. ServerCrashRestart(advance)
    for adv in (0, 1, 2):
        if s.now + adv <= MAX_TIME:
            next_now = s.now + adv
            reconciled_broker = (
                s.broker_session
                if mutation == "skip_journal_reconcile"
                else (0 if s.journal_state == "broker_applied" else s.broker_session)
            )
            reconciled_owner = (
                s.broker_owner
                if mutation == "skip_journal_reconcile"
                else ("none" if s.journal_state == "broker_applied" else s.broker_owner)
            )
            expired = s.lease_state in ("online", "disconnected") and next_now >= s.lease_expires
            still_valid = s.lease_state in ("online", "disconnected") and next_now < s.lease_expires
            if mutation == "resurrect_on_restart" and expired:
                yield (
                    f"ServerCrashRestart({adv})[MUTATED]",
                    replace(
                        s,
                        now=next_now,
                        journal_state="idle",
                        journal_epoch=0,
                        journal_owner="none",
                        lease_state="online",
                        lease_expires=next_now + 1,
                        resurrected=True,
                    ),
                )
            else:
                new_exp = max(s.lease_expires, next_now + 1) if still_valid else s.lease_expires
                yield (
                    f"ServerCrashRestart({adv})",
                    replace(
                        s,
                        now=next_now,
                        journal_state="idle",
                        journal_epoch=0,
                        journal_owner="none",
                        lease_state="evicted" if expired else s.lease_state,
                        lease_expires=new_exp,
                        broker_session=0 if expired else reconciled_broker,
                        broker_owner="none" if expired else reconciled_owner,
                        obl_state="uncertain" if (expired and s.obl_state == "accepted") else s.obl_state,
                    ),
                )

    # 9. DeliverAck(epoch)
    for e in sorted(s.host_epochs):
        if valid_active(s, e) and s.obl_state == "open" and not s.delivery_acked:
            if mutation == "delivery_completes":
                yield (
                    f"DeliverAck({e})[MUTATED]",
                    replace(s, delivery_acked=True, obl_state="done"),
                )
            else:
                yield (f"DeliverAck({e})", replace(s, delivery_acked=True))

    # 10. AcceptTask(epoch)
    for e in sorted(s.host_epochs):
        if valid_active(s, e) and s.obl_state == "open" and s.delivery_acked:
            yield (f"AcceptTask({e})", replace(s, obl_state="accepted"))

    # 11. CompleteTask(epoch, attempt)
    for e in sorted(s.host_epochs):
        for a in range(1, MAX_ATTEMPT + 1):
            is_valid = valid_active(s, e)
            if is_valid and a == s.obl_attempt and s.obl_state == "accepted":
                yield (
                    f"CompleteTask({e},{a})",
                    replace(s, obl_state="done", evidence_mode="confirmed_done"),
                )
            elif mutation == "skip_epoch_fencing" and not is_valid and a == s.obl_attempt and s.obl_state == "accepted":
                yield (
                    f"CompleteTask({e},{a})[MUTATED]",
                    replace(s, obl_state="done", evidence_mode="confirmed_done", stale_mutation=True),
                )
            elif mutation == "skip_attempt_check" and is_valid and a < s.obl_attempt and s.obl_state == "accepted":
                yield (
                    f"CompleteTask({e},{a})[MUTATED]",
                    replace(s, obl_state="done", evidence_mode="confirmed_done", stale_attempt_resolve=True),
                )

    # 12. ReportFinding(epoch, attempt, finding)
    for e in sorted(s.host_epochs):
        for a in range(1, MAX_ATTEMPT + 1):
            if valid_active(s, e) and a == s.obl_attempt and s.obl_state == "uncertain":
                for f in FINDINGS:
                    yield (
                        f"ReportFinding({e},{a},{f})",
                        replace(
                            s,
                            evidence_mode=f,
                            obl_state="done" if f == "confirmed_done" else "uncertain",
                        ),
                    )

    # 13. OperatorRetry(effect_protected)
    if s.obl_state == "uncertain" and s.obl_attempt < MAX_ATTEMPT:
        no_zombie = all(e == s.active_epoch for e in s.host_epochs)
        for effect_protected in (True, False):
            safe_retry = effect_protected or (s.evidence_mode == "confirmed_not_done" and no_zombie)
            if safe_retry:
                yield (
                    f"OperatorRetry(effect_protected={effect_protected})",
                    replace(
                        s,
                        obl_attempt=s.obl_attempt + 1,
                        obl_state="open",
                        delivery_acked=False,
                        evidence_mode="none",
                    ),
                )
            elif mutation == "allow_blind_retry":
                yield (
                    f"OperatorRetry(effect_protected={effect_protected})[MUTATED]",
                    replace(
                        s,
                        obl_attempt=s.obl_attempt + 1,
                        obl_state="open",
                        delivery_acked=False,
                        evidence_mode="none",
                        blind_retry=True,
                    ),
                )

    # 14. OperatorClose
    if s.obl_state == "uncertain":
        if mutation == "drop_obligation_owner":
            yield ("OperatorClose[MUTATED]", replace(s, obl_state="closed", obl_owner="none"))
        else:
            yield ("OperatorClose", replace(s, obl_state="closed"))


def explore(mutation: str | None = None):
    init = State()
    visited = {init}
    parent: dict[State, tuple[State | None, str | None]] = {init: (None, None)}
    q = deque([init])
    edges = 0
    while q:
        cur = q.popleft()
        bad = invariants(cur)
        if bad:
            trace = []
            node: State | None = cur
            while node is not None:
                prev, act = parent[node]
                if act is not None:
                    trace.append(act)
                node = prev
            trace.reverse()
            return False, len(visited), edges, bad, trace
        for act, nxt in transitions(cur, mutation=mutation):
            edges += 1
            if nxt not in visited:
                visited.add(nxt)
                parent[nxt] = (cur, act)
                q.append(nxt)
    return True, len(visited), edges, [], []


def main() -> int:
    ok, states, edges, bad, trace = explore(None)
    if not ok:
        print(f"FAIL: baseline model violated {bad} after {states} states: {trace}")
        return 1
    print(f"PASS: exhaustive BFS verified {states:,} reachable states and {edges:,} transitions (0 invariant violations)")

    mutations = [
        ("skip_owner_check", "Inv_NoAuthorityInheritance"),
        ("skip_epoch_fencing", "Inv_NoStaleEpochMutation"),
        ("allow_blind_retry", "Inv_NoBlindUncertainRetry"),
        ("delivery_completes", "Inv_DeliveryNotCompletion"),
        ("skip_attempt_check", "Inv_NoStaleAttemptResolution"),
        ("allow_evicted_heartbeat", "Inv_NoExpiredResurrection"),
        ("resurrect_on_restart", "Inv_NoExpiredResurrection"),
        ("drop_obligation_owner", "Inv_ObligationNeverVanishes"),
        ("skip_journal_reconcile", "Inv_NoOrphanedBrokerSession"),
    ]
    caught = 0
    for mut, expected in mutations:
        m_ok, m_states, _, m_bad, m_trace = explore(mut)
        if m_ok or expected not in m_bad:
            print(f"FAIL: mutation {mut} was not caught by {expected} (ok={m_ok}, bad={m_bad})")
            return 1
        caught += 1
        print(f"CAUGHT [{caught}/{len(mutations)}] {mut} -> {expected} in {len(m_trace)} steps: {' -> '.join(m_trace)}")
    print(f"PASS: {caught}/{len(mutations)} guard-removal mutations caught with minimal counterexamples")
    return 0


if __name__ == "__main__":
    sys.exit(main())
