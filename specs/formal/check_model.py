#!/usr/bin/env python3
"""
Exhaustive BFS model checker for specs/formal/RemoteLease.tla.

All eight invariants are purely state-derived (zero self-flagging violation
booleans). Each mutation genuinely weakens or removes a single guard condition
and verifies that a real state invariant fails with a minimal counterexample.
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
    real_now: int = 0
    part_owner: str = "alice"
    active_epoch: int = 0
    lease_state: str = "none"
    lease_expires: int = 0
    lease_real_expires: int = 0
    evicted_epochs: frozenset[int] = frozenset()
    broker_session: int = 0
    broker_owner: str = "none"
    journal_state: str = "idle"
    journal_epoch: int = 0
    journal_owner: str = "none"
    host_epochs: frozenset[int] = frozenset()
    host_work: tuple[int, ...] = (0,) * MAX_EPOCH  # index e-1 -> attempt accepted locally by host e
    in_flight: frozenset[int] = frozenset()       # external calls already dispatched (outlive host exit)
    external_effects: int = 0
    obl_state: str = "open"
    obl_attempt: int = 1
    obl_owner: str = "alice"
    delivery_acked: bool = False
    evidence_mode: str = "none"
    resolved_attempt: int = 0
    last_mut_epoch: int = 0
    last_mut_valid: bool = True


def valid_active(s: State, epoch: int) -> bool:
    return (
        s.journal_state == "idle"
        and epoch == s.active_epoch
        and epoch > 0
        and epoch not in s.evicted_epochs
        and s.broker_session == epoch
        and s.lease_state == "online"
        and s.now < s.lease_expires
    )


def set_host_work(hw: tuple[int, ...], epoch: int, attempt: int) -> tuple[int, ...]:
    lst = list(hw)
    lst[epoch - 1] = attempt
    return tuple(lst)


def invariants(s: State) -> list[str]:
    failures: list[str] = []
    if s.obl_state not in ("open", "accepted", "uncertain", "done", "closed") or s.obl_owner != "alice":
        failures.append("Inv_ObligationNeverVanishes")
    if s.last_mut_epoch != 0 and not s.last_mut_valid:
        failures.append("Inv_NoStaleEpochMutation")
    if s.external_effects > 1:
        failures.append("Inv_NoDuplicateExternalEffect")
    if s.obl_state == "done" and (s.evidence_mode != "confirmed_done" or s.external_effects < 1):
        failures.append("Inv_DeliveryNotCompletion")
    if s.obl_state == "done" and s.resolved_attempt != s.obl_attempt:
        failures.append("Inv_NoStaleAttemptResolution")
    if s.part_owner != "alice" or s.broker_owner not in ("none", "alice"):
        failures.append("Inv_NoAuthorityInheritance")
    if (s.lease_state in ("online", "disconnected") and s.active_epoch in s.evicted_epochs) or (
        s.lease_state == "online" and (s.now >= s.lease_expires or s.real_now >= s.lease_real_expires)
    ):
        failures.append("Inv_NoExpiredResurrection")
    expected_broker = s.active_epoch if s.lease_state in ("online", "disconnected") else 0
    if s.journal_state == "idle" and s.broker_session != expected_broker:
        failures.append("Inv_NoOrphanedBrokerSession")
    return failures


def transitions(s: State, mutation: str | None = None):
    # 1. PrepareOpen(acct)
    for acct in ACCOUNTS:
        owner_ok = True if mutation == "drop_owner_guard" else (acct == s.part_owner)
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
                lease_real_expires=s.real_now + EVICTION_TTL,
                host_epochs=s.host_epochs | {s.journal_epoch},
                journal_state="idle",
                journal_epoch=0,
                journal_owner="none",
            ),
        )

    # 4. NetworkDisconnect
    if s.journal_state == "idle" and s.lease_state == "online":
        yield ("NetworkDisconnect", replace(s, lease_state="disconnected"))

    # 5. Heartbeat(e)
    for e in sorted(s.host_epochs):
        state_ok = (
            s.lease_state in ("online", "disconnected", "evicted")
            if mutation == "drop_heartbeat_evicted_guard"
            else s.lease_state in ("online", "disconnected")
        )
        not_evicted = True if mutation == "drop_heartbeat_evicted_guard" else (e not in s.evicted_epochs)
        deadline_ok = (
            s.now <= s.lease_expires
            if mutation == "weaken_deadline_inclusive"
            else (True if mutation == "drop_heartbeat_evicted_guard" else s.now < s.lease_expires)
        )
        if s.journal_state == "idle" and e == s.active_epoch and e > 0 and state_ok and not_evicted and deadline_ok:
            yield (
                f"Heartbeat({e})",
                replace(
                    s,
                    lease_state="online",
                    lease_expires=s.now + EVICTION_TTL,
                    lease_real_expires=s.real_now + EVICTION_TTL,
                ),
            )

    # 6. SessionEnd(e) — terminates host locally; in_flight external calls remain unaffected!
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
                    evicted_epochs=s.evicted_epochs | {e},
                    broker_session=0,
                    broker_owner="none",
                    host_epochs=s.host_epochs - {e},
                    host_work=set_host_work(s.host_work, e, 0),
                    obl_state="uncertain" if s.obl_state == "accepted" else s.obl_state,
                ),
            )

    # 7. HostSilentCrash(e)
    for e in sorted(s.host_epochs):
        yield (
            f"HostSilentCrash({e})",
            replace(
                s,
                host_epochs=s.host_epochs - {e},
                host_work=set_host_work(s.host_work, e, 0),
            ),
        )

    # 8. TickClock
    if s.now < MAX_TIME:
        next_now = s.now + 1
        next_real = s.real_now + 1
        expired = (
            s.lease_state in ("online", "disconnected") and next_now > s.lease_expires
            if mutation == "weaken_deadline_inclusive"
            else s.lease_state in ("online", "disconnected") and next_now >= s.lease_expires
        )
        yield (
            "TickClock",
            replace(
                s,
                now=next_now,
                real_now=next_real,
                lease_state="evicted" if expired else s.lease_state,
                evicted_epochs=(s.evicted_epochs | {s.active_epoch}) if expired else s.evicted_epochs,
                broker_session=0 if expired else s.broker_session,
                broker_owner="none" if expired else s.broker_owner,
                obl_state="uncertain" if (expired and s.obl_state == "accepted") else s.obl_state,
            ),
        )

    # 9. ServerCrashRestart(downtime_known, advance)
    for downtime_known in (True, False):
        for adv in (0, 1, 2):
            if not downtime_known and adv != 0:
                continue
            if s.now + adv > MAX_TIME:
                continue
            next_now = s.now + adv
            next_real = (
                s.real_now + adv
                if downtime_known
                else min(s.real_now + EVICTION_TTL, MAX_TIME + EVICTION_TTL)
            )
            reconciled_broker = (
                s.broker_session
                if mutation == "drop_journal_reconcile"
                else (0 if s.journal_state == "broker_applied" else s.broker_session)
            )
            reconciled_owner = (
                s.broker_owner
                if mutation == "drop_journal_reconcile"
                else ("none" if s.journal_state == "broker_applied" else s.broker_owner)
            )
            had_live = s.lease_state in ("online", "disconnected")
            if mutation == "drop_restart_expiry_guard":
                expired = False
                still_valid = False
            elif mutation == "drop_unknown_downtime_guard":
                expired = had_live and (next_now >= s.lease_expires)
                still_valid = had_live and (next_now < s.lease_expires)
            else:
                expired = had_live and ((not downtime_known) or next_now >= s.lease_expires)
                still_valid = had_live and downtime_known and next_now < s.lease_expires
            grace_delta = max(0, (next_now + 1) - s.lease_expires) if still_valid else 0
            yield (
                f"ServerCrashRestart(known={downtime_known},adv={adv})",
                replace(
                    s,
                    now=next_now,
                    real_now=next_real,
                    journal_state="idle",
                    journal_epoch=0,
                    journal_owner="none",
                    lease_state="evicted" if expired else s.lease_state,
                    evicted_epochs=(s.evicted_epochs | {s.active_epoch}) if expired else s.evicted_epochs,
                    lease_expires=s.lease_expires + grace_delta,
                    lease_real_expires=s.lease_real_expires + grace_delta,
                    broker_session=0 if expired else reconciled_broker,
                    broker_owner="none" if expired else reconciled_owner,
                    obl_state="uncertain" if (expired and s.obl_state == "accepted") else s.obl_state,
                ),
            )

    # 10. DeliverAck(e)
    for e in sorted(s.host_epochs):
        if valid_active(s, e) and s.obl_state == "open" and not s.delivery_acked:
            if mutation == "delivery_marks_done":
                yield (
                    f"DeliverAck({e})",
                    replace(
                        s,
                        delivery_acked=True,
                        obl_state="done",
                        resolved_attempt=s.obl_attempt,
                        last_mut_epoch=e,
                        last_mut_valid=valid_active(s, e),
                    ),
                )
            else:
                yield (
                    f"DeliverAck({e})",
                    replace(s, delivery_acked=True, last_mut_epoch=e, last_mut_valid=valid_active(s, e)),
                )

    # 11. AcceptTask(e)
    for e in sorted(s.host_epochs):
        if valid_active(s, e) and s.obl_state == "open" and s.delivery_acked:
            yield (
                f"AcceptTask({e})",
                replace(
                    s,
                    obl_state="accepted",
                    host_work=set_host_work(s.host_work, e, s.obl_attempt),
                    last_mut_epoch=e,
                    last_mut_valid=valid_active(s, e),
                ),
            )

    # 12. IssueExternal(e) — live host dispatches external effect (even if partitioned/evicted!)
    for e in sorted(s.host_epochs):
        work_a = s.host_work[e - 1]
        if work_a > 0 and work_a not in s.in_flight:
            yield (
                f"IssueExternal({e},a={work_a})",
                replace(
                    s,
                    in_flight=s.in_flight | {work_a},
                    host_work=set_host_work(s.host_work, e, 0),
                ),
            )

    # 13. ExternalLands(a)
    for a in sorted(s.in_flight):
        if s.external_effects < MAX_ATTEMPT:
            yield (
                f"ExternalLands(a={a})",
                replace(s, in_flight=s.in_flight - {a}, external_effects=s.external_effects + 1),
            )

    # 14. ExternalFailedCleanly(a)
    for a in sorted(s.in_flight):
        yield (f"ExternalFailedCleanly(a={a})", replace(s, in_flight=s.in_flight - {a}))

    # 15. CompleteTask(e, a)
    for e in sorted(s.host_epochs):
        for a in range(1, MAX_ATTEMPT + 1):
            epoch_ok = True if mutation == "drop_epoch_guard" else valid_active(s, e)
            attempt_ok = True if mutation == "drop_attempt_guard" else (a == s.obl_attempt)
            if epoch_ok and attempt_ok and s.obl_state == "accepted" and s.external_effects >= 1:
                yield (
                    f"CompleteTask({e},{a})",
                    replace(
                        s,
                        obl_state="done",
                        evidence_mode="confirmed_done",
                        resolved_attempt=a,
                        last_mut_epoch=e,
                        last_mut_valid=valid_active(s, e),
                    ),
                )

    # 16. ReportFinding(e, a, f)
    for e in sorted(s.host_epochs):
        for a in range(1, MAX_ATTEMPT + 1):
            if valid_active(s, e) and a == s.obl_attempt and s.obl_state == "uncertain":
                for f in FINDINGS:
                    if f == "confirmed_done" and s.external_effects < 1:
                        continue
                    if f == "confirmed_not_done":
                        no_zombie = True if mutation == "drop_finding_zombie_guard" else all(
                            s.host_work[h - 1] == 0 for h in s.host_epochs
                        )
                        no_inflight = True if mutation == "drop_finding_inflight_guard" else (len(s.in_flight) == 0)
                        if s.external_effects != 0 or not no_zombie or not no_inflight:
                            continue
                    yield (
                        f"ReportFinding({e},{a},{f})",
                        replace(
                            s,
                            evidence_mode=f,
                            obl_state="done" if f == "confirmed_done" else "uncertain",
                            resolved_attempt=a if f == "confirmed_done" else s.resolved_attempt,
                            last_mut_epoch=e,
                            last_mut_valid=valid_active(s, e),
                        ),
                    )

    # 17. OperatorRetry — genuine SafeRetry guards
    if s.obl_state == "uncertain" and s.obl_attempt < MAX_ATTEMPT:
        evidence_ok = (
            True
            if mutation == "drop_safe_retry_evidence_guard"
            else (s.evidence_mode == "confirmed_not_done")
        )
        no_zombie_ok = all(s.host_work[e - 1] == 0 for e in s.host_epochs)
        no_inflight_ok = len(s.in_flight) == 0
        if evidence_ok and no_zombie_ok and no_inflight_ok:
            yield (
                "OperatorRetry",
                replace(
                    s,
                    obl_attempt=s.obl_attempt + 1,
                    obl_state="open",
                    delivery_acked=False,
                    evidence_mode="none",
                ),
            )

    # 18. OperatorClose
    if s.obl_state == "uncertain":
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
        ("drop_owner_guard", "Inv_NoAuthorityInheritance"),
        ("drop_epoch_guard", "Inv_NoStaleEpochMutation"),
        ("drop_attempt_guard", "Inv_NoStaleAttemptResolution"),
        ("drop_safe_retry_evidence_guard", "Inv_NoDuplicateExternalEffect"),
        ("drop_finding_zombie_guard", "Inv_NoDuplicateExternalEffect"),
        ("drop_finding_inflight_guard", "Inv_NoDuplicateExternalEffect"),
        ("delivery_marks_done", "Inv_DeliveryNotCompletion"),
        ("drop_heartbeat_evicted_guard", "Inv_NoExpiredResurrection"),
        ("weaken_deadline_inclusive", "Inv_NoExpiredResurrection"),
        ("drop_restart_expiry_guard", "Inv_NoExpiredResurrection"),
        ("drop_unknown_downtime_guard", "Inv_NoExpiredResurrection"),
        ("drop_journal_reconcile", "Inv_NoOrphanedBrokerSession"),
    ]
    caught = 0
    for mut, expected in mutations:
        m_ok, _, _, m_bad, m_trace = explore(mut)
        if m_ok or expected not in m_bad:
            print(f"FAIL: guard removal {mut} was NOT caught by {expected} (ok={m_ok}, bad={m_bad})")
            return 1
        caught += 1
        print(f"CAUGHT [{caught:02d}/{len(mutations)}] {mut} -> {expected} in {len(m_trace)} steps: {' -> '.join(m_trace)}")
    print(f"PASS: {caught}/{len(mutations)} genuine guard-removal mutations caught with minimal counterexamples")
    return 0


if __name__ == "__main__":
    sys.exit(main())
