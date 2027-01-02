#!/usr/bin/env python3
"""
Exhaustive BFS model checker for specs/formal/RemoteLease.tla.

Verifies all eight state-derived safety invariants and strict clock monotonicity
(now' >= now and real_now' >= real_now) using an independent authorization observer
(AuthorizedContract) decoupled from the implementation guard (ValidActive).
Also confirms restart grace genuinely extends live leases, runs 19 named fault
mutations (including shared-guard weakening, disconnected unknown-downtime
retention, older-attempt completion, and a 3-epoch stale-finding check).
"""
from __future__ import annotations

from collections import deque
from dataclasses import dataclass, replace
import sys

ACCOUNTS = ("alice", "bob")
FINDINGS = ("no_evidence_found", "confirmed_not_done", "confirmed_done")


@dataclass(frozen=True)
class Config:
    max_epoch: int = 2
    max_attempt: int = 2
    max_time: int = 4
    eviction_ttl: int = 3
    restart_grace: int = 2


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
    recovery_cut: int = 0
    journal_epoch: int = 0
    journal_owner: str = "none"
    host_epochs: frozenset[int] = frozenset()
    host_work: tuple[int, ...] = (0, 0)
    in_flight: frozenset[int] = frozenset()
    external_effects: int = 0
    obl_state: str = "open"
    obl_attempt: int = 1
    obl_owner: str = "alice"
    delivery_acked: bool = False
    evidence_mode: str = "none"
    resolved_attempt: int = 0
    last_mut_epoch: int = 0
    last_mut_valid: bool = True
    last_unknown_evict_ok: bool = True


def valid_active(s: State, epoch: int, mutation: str | None = None) -> bool:
    """Implementation enforcement predicate."""
    online_ok = True if mutation == "weaken_valid_active_online" else (s.lease_state == "online")
    return (
        s.journal_state == "idle"
        and epoch == s.active_epoch
        and epoch > 0
        and epoch not in s.evicted_epochs
        and s.broker_session == epoch
        and online_ok
        and s.now < s.lease_expires
    )


def authorized_contract(s: State, epoch: int) -> bool:
    """Independent specification observer (never calls valid_active)."""
    return (
        s.journal_state == "idle"
        and epoch == s.active_epoch
        and epoch > 0
        and epoch not in s.evicted_epochs
        and s.broker_session == epoch
        and s.lease_state == "online"
        and s.now < s.lease_expires
        and s.real_now < s.lease_real_expires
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
    if (
        (s.lease_state in ("online", "disconnected") and s.active_epoch in s.evicted_epochs)
        or (
            s.lease_state in ("online", "disconnected")
            and (s.now >= s.lease_expires or s.real_now >= s.lease_real_expires)
        )
        or not s.last_unknown_evict_ok
    ):
        failures.append("Inv_NoExpiredResurrection")
    expected_broker = s.active_epoch if s.lease_state in ("online", "disconnected") else 0
    if s.journal_state == "idle" and s.broker_session != expected_broker:
        failures.append("Inv_NoOrphanedBrokerSession")
    return failures


def transitions(s: State, cfg: Config, mutation: str | None = None):
    # 1. PrepareOpen(acct)
    for acct in ACCOUNTS:
        owner_ok = True if mutation == "drop_owner_guard" else (acct == s.part_owner)
        if (
            owner_ok
            and s.journal_state == "idle"
            and s.lease_state in ("none", "evicted", "ended")
            and s.active_epoch < cfg.max_epoch
        ):
            yield (
                f"PrepareOpen({acct})",
                replace(
                    s,
                    journal_state="prepared",
                    journal_epoch=s.active_epoch + 1,
                    journal_owner=acct,
                    lease_expires=s.now + cfg.eviction_ttl,
                    lease_real_expires=s.real_now + cfg.eviction_ttl,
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
                lease_expires=s.now + cfg.eviction_ttl,
                lease_real_expires=s.real_now + cfg.eviction_ttl,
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
                    lease_expires=s.now + cfg.eviction_ttl,
                    lease_real_expires=s.real_now + cfg.eviction_ttl,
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
    if s.journal_state == "idle" and s.now < cfg.max_time:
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

    # 9. ServerCrashRestart: non-overlapping (known=True, adv in 0..2) and (known=False, adv=0)
    for downtime_known, adv in ((True, 0), (True, 1), (True, 2), (False, 0)):
        if s.now + adv > cfg.max_time:
            continue
        next_now = s.now + adv
        if downtime_known:
            next_real = s.real_now + adv
        else:
            next_real = (
                s.now + cfg.eviction_ttl
                if (s.real_now - s.now) < cfg.eviction_ttl
                else s.real_now
            )
        # A committed broker row survives recovery, including another crash
        # while the room is still closed. Preserve the FIRST restart cut.
        pending = s.journal_state in ("broker_applied", "recovering", "recovering_unknown")
        if mutation == "drop_journal_reconcile":
            pending = False
        sticky = s.journal_state == "recovering_unknown" and mutation != "forget_unknown_on_recrash"
        phase = "recovering_unknown" if not downtime_known or sticky else "recovering"
        first_cut = next_now if s.journal_state == "broker_applied" else s.recovery_cut
        burned = s.journal_state == "prepared"
        had_live = s.lease_state in ("online", "disconnected")
        if mutation == "drop_restart_expiry_guard":
            expired = had_live and (not downtime_known)
            still_valid = False
        elif mutation == "drop_unknown_downtime_guard":
            expired = had_live and (next_now >= s.lease_expires)
            still_valid = had_live and (next_now < s.lease_expires)
        elif mutation == "retain_disconnected_unknown":
            expired = had_live and (
                (not downtime_known and s.lease_state == "online") or next_now >= s.lease_expires
            )
            still_valid = had_live and downtime_known and next_now < s.lease_expires
        else:
            expired = had_live and ((not downtime_known) or next_now >= s.lease_expires)
            still_valid = had_live and downtime_known and next_now < s.lease_expires
        grace_delta = max(0, (next_now + cfg.restart_grace) - s.lease_expires) if still_valid else 0
        next_lease_state = "evicted" if expired else s.lease_state
        next_unknown_ok = (
            (next_lease_state == "evicted")
            if (not downtime_known and had_live)
            else s.last_unknown_evict_ok
        )
        yield (
            f"ServerCrashRestart(known={downtime_known},adv={adv})",
            replace(
                s,
                now=next_now,
                real_now=next_real,
                active_epoch=s.journal_epoch if burned else s.active_epoch,
                recovery_cut=first_cut if pending else 0,
                journal_state=phase if pending else "idle",
                journal_epoch=s.journal_epoch if pending else 0,
                journal_owner=s.journal_owner if pending else "none",
                lease_state="ended" if burned else next_lease_state,
                evicted_epochs=(s.evicted_epochs | {s.active_epoch}) if expired else s.evicted_epochs,
                lease_expires=s.lease_expires + grace_delta,
                lease_real_expires=s.lease_real_expires + grace_delta,
                broker_session=0 if expired else s.broker_session,
                broker_owner="none" if expired else s.broker_owner,
                obl_state="uncertain" if (expired and s.obl_state == "accepted") else s.obl_state,
                last_unknown_evict_ok=next_unknown_ok,
            ),
        )

    # Reconcile a positive open witness before admission. A terminal
    # receipt consumes the epoch without creating a live host.
    if (s.journal_state in ("recovering", "recovering_unknown")
            and s.broker_session == s.journal_epoch and s.broker_owner == s.journal_owner):
        unknown = s.journal_state == "recovering_unknown" and mutation != "ignore_unknown_open"
        expire_open = unknown or s.now >= s.lease_expires
        grace = 0 if expire_open else max(0, s.recovery_cut + cfg.restart_grace - s.lease_expires)
        generation = s.active_epoch if mutation == "discard_open_witness" else s.journal_epoch
        yield (
            "FinishRecovery",
            replace(
                s,
                active_epoch=generation,
                lease_state="evicted" if expire_open else "online",
                lease_expires=s.lease_expires + grace,
                lease_real_expires=s.lease_real_expires + grace,
                broker_session=0 if expire_open else s.broker_session,
                broker_owner="none" if expire_open else s.broker_owner,
                evicted_epochs=s.evicted_epochs | {s.journal_epoch} if expire_open else s.evicted_epochs,
                host_epochs=s.host_epochs if expire_open else s.host_epochs | {s.journal_epoch},
                journal_state="idle", journal_epoch=0, journal_owner="none", recovery_cut=0,
            ),
        )

    # 10. DeliverAck(e)
    for e in sorted(s.host_epochs):
        if valid_active(s, e, mutation) and s.obl_state == "open" and not s.delivery_acked:
            if mutation == "delivery_marks_done":
                yield (
                    f"DeliverAck({e})",
                    replace(
                        s,
                        delivery_acked=True,
                        obl_state="done",
                        resolved_attempt=s.obl_attempt,
                        last_mut_epoch=e,
                        last_mut_valid=authorized_contract(s, e),
                    ),
                )
            else:
                yield (
                    f"DeliverAck({e})",
                    replace(
                        s,
                        delivery_acked=True,
                        last_mut_epoch=e,
                        last_mut_valid=authorized_contract(s, e),
                    ),
                )

    # 11. AcceptTask(e)
    for e in sorted(s.host_epochs):
        if valid_active(s, e, mutation) and s.obl_state == "open" and s.delivery_acked:
            yield (
                f"AcceptTask({e})",
                replace(
                    s,
                    obl_state="accepted",
                    host_work=set_host_work(s.host_work, e, s.obl_attempt),
                    last_mut_epoch=e,
                    last_mut_valid=authorized_contract(s, e),
                ),
            )

    # 12. IssueExternal(e)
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
        if s.external_effects < cfg.max_attempt:
            yield (
                f"ExternalLands(a={a})",
                replace(s, in_flight=s.in_flight - {a}, external_effects=s.external_effects + 1),
            )

    # 14. ExternalFailedCleanly(a)
    for a in sorted(s.in_flight):
        yield (f"ExternalFailedCleanly(a={a})", replace(s, in_flight=s.in_flight - {a}))

    # 15. CompleteTask(e, a)
    for e in sorted(s.host_epochs):
        for a in range(1, cfg.max_attempt + 1):
            epoch_ok = True if mutation == "drop_epoch_guard" else valid_active(s, e, mutation)
            if mutation == "drop_attempt_guard":
                attempt_ok = True
            elif mutation == "drop_attempt_guard_older_only":
                attempt_ok = a <= s.obl_attempt
            else:
                attempt_ok = a == s.obl_attempt
            if epoch_ok and attempt_ok and s.obl_state == "accepted" and s.external_effects >= 1:
                yield (
                    f"CompleteTask({e},{a})",
                    replace(
                        s,
                        obl_state="done",
                        evidence_mode="confirmed_done",
                        resolved_attempt=a,
                        last_mut_epoch=e,
                        last_mut_valid=authorized_contract(s, e),
                    ),
                )

    # 16. ReportFinding(e, a, f)
    for e in sorted(s.host_epochs):
        for a in range(1, cfg.max_attempt + 1):
            attempt_ok = (
                a <= s.obl_attempt
                if mutation == "drop_report_finding_older_only"
                else (a == s.obl_attempt)
            )
            if valid_active(s, e, mutation) and attempt_ok and s.obl_state == "uncertain":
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
                            last_mut_valid=authorized_contract(s, e),
                        ),
                    )

    # 17. OperatorRetry
    if s.journal_state == "idle" and s.obl_state == "uncertain" and s.obl_attempt < cfg.max_attempt:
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
    if s.journal_state == "idle" and s.obl_state == "uncertain":
        yield ("OperatorClose", replace(s, obl_state="closed"))


def recovered(cur: State, nxt: State) -> bool:
    """Observe the transition independently of the restart branch."""
    if cur.journal_state not in ("recovering", "recovering_unknown"):
        return True
    if nxt.journal_state != "idle":
        return (nxt.recovery_cut == cur.recovery_cut
                and nxt.journal_epoch == cur.journal_epoch
                and (cur.journal_state != "recovering_unknown"
                     or nxt.journal_state == "recovering_unknown"))
    if nxt.active_epoch != cur.journal_epoch:
        return False
    if cur.journal_state == "recovering_unknown" or cur.now >= cur.lease_expires:
        return nxt.lease_state == "evicted" and nxt.broker_session == 0
    return nxt.lease_state == "online" and nxt.broker_session == cur.journal_epoch


def explore(cfg: Config, mutation: str | None = None):
    init = State(host_work=(0,) * cfg.max_epoch)
    visited = {init}
    parent: dict[State, tuple[State | None, str | None]] = {init: (None, None)}
    q = deque([init])
    edges = 0
    grace_extensions = 0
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
            return False, len(visited), edges, grace_extensions, bad, trace
        for act, nxt in transitions(cur, cfg, mutation=mutation):
            edges += 1
            monotonic = nxt.now >= cur.now and nxt.real_now >= cur.real_now
            if not monotonic or not recovered(cur, nxt):
                trace = [act]
                node = cur
                while node is not None:
                    prev, prev_act = parent[node]
                    if prev_act is not None:
                        trace.append(prev_act)
                    node = prev
                trace.reverse()
                return False, len(visited), edges, grace_extensions, ["Prop_MonotonicClocks" if not monotonic else "Prop_Recovery"], trace
            if act.startswith("ServerCrashRestart(known=True") and nxt.lease_expires > cur.lease_expires:
                grace_extensions += 1
            if nxt not in visited:
                visited.add(nxt)
                parent[nxt] = (cur, act)
                q.append(nxt)
    return True, len(visited), edges, grace_extensions, [], []


def main() -> int:
    base = Config()
    ok, states, edges, grace_ext, bad, trace = explore(base, None)
    if not ok:
        print(f"FAIL: baseline violated {bad} after {states} states: {trace}")
        return 1
    if grace_ext == 0:
        print("FAIL: restart grace never extended any live lease in baseline configuration")
        return 1
    print(
        f"PASS: exhaustive BFS verified {states:,} reachable states and {edges:,} transitions "
        f"(0 invariant violations, 0 clock regressions, {grace_ext:,} restart-grace extensions)"
    )

    mutations: list[tuple[str, Config, str]] = [
        ("drop_owner_guard", base, "Inv_NoAuthorityInheritance"),
        ("drop_epoch_guard", base, "Inv_NoStaleEpochMutation"),
        ("weaken_valid_active_online", base, "Inv_NoStaleEpochMutation"),
        ("drop_attempt_guard", base, "Inv_NoStaleAttemptResolution"),
        ("drop_attempt_guard_older_only", base, "Inv_NoStaleAttemptResolution"),
        ("drop_report_finding_older_only", Config(max_epoch=3), "Inv_NoStaleAttemptResolution"),
        ("drop_safe_retry_evidence_guard", base, "Inv_NoDuplicateExternalEffect"),
        ("drop_finding_zombie_guard", base, "Inv_NoDuplicateExternalEffect"),
        ("drop_finding_inflight_guard", base, "Inv_NoDuplicateExternalEffect"),
        ("delivery_marks_done", base, "Inv_DeliveryNotCompletion"),
        ("drop_heartbeat_evicted_guard", base, "Inv_NoExpiredResurrection"),
        ("weaken_deadline_inclusive", base, "Inv_NoExpiredResurrection"),
        ("drop_restart_expiry_guard", base, "Inv_NoExpiredResurrection"),
        ("drop_unknown_downtime_guard", base, "Inv_NoExpiredResurrection"),
        ("retain_disconnected_unknown", base, "Inv_NoExpiredResurrection"),
        ("drop_journal_reconcile", base, "Inv_NoOrphanedBrokerSession"),
        ("discard_open_witness", base, "Prop_Recovery"),
        ("ignore_unknown_open", base, "Prop_Recovery"),
        ("forget_unknown_on_recrash", base, "Prop_Recovery"),
    ]
    caught = 0
    for mut, cfg, expected in mutations:
        m_ok, _, _, _, m_bad, m_trace = explore(cfg, mut)
        if m_ok or expected not in m_bad:
            print(f"FAIL: mutation {mut} (MaxEpoch={cfg.max_epoch}) was NOT caught by {expected} (ok={m_ok}, bad={m_bad})")
            return 1
        caught += 1
        print(
            f"CAUGHT [{caught:02d}/{len(mutations)}] {mut} (MaxEpoch={cfg.max_epoch}) -> {expected} "
            f"in {len(m_trace)} steps: {' -> '.join(m_trace)}"
        )
    print(f"PASS: {caught}/{len(mutations)} named fault mutations caught with minimal counterexamples")
    return 0



@dataclass(frozen=True)
class Image:
    phase: str = "live"
    origin: str = "queued"
    job: str = "queued"
    gate: bool = True
    rid: int = 0
    ticket: int = 1
    lease: int = 1
    session: int = 1
    floor: int = 1
    clock: int = 1
    evicted: bool = False
    slot: int = 1
    review: int = 1
    worker: bool = False
    flight: bool = False
    effects: int = 0
    later: bool = False
    indexed: bool = False
    crashes: int = 0


def restore_steps(s, fault):
    if s.phase == "live":
        for kind in ("queued", "claimed"):
            yield "Capture", replace(s, phase="cut", job=kind, origin=kind)
    if s.phase == "cut":
        if s.job != "accepted":
            yield "Accept", replace(s, job="accepted", worker=True)
        if not s.later:
            yield "Create", replace(s, later=True, indexed=fault != "lose_index")
        yield "BeginRestore", replace(s, phase="held", rid=2, gate=False, floor=2,
                                      clock=2, evicted=True)
    if s.phase == "held":
        yield "RestoreFromBackup", replace(s, phase="staged", job=s.origin, lease=1,
                                            session=1, slot=1 if fault == "mixed_slot" else 2,
                                            flight=s.flight and fault != "rewind_io",
                                            floor=1 if fault == "reuse_floor" else s.floor)
    if s.phase == "staged":
        task = "held"
        if fault == "skip_queued" and s.origin == "queued":
            task = "queued"
        if fault == "pass_first" and s.origin == "claimed":
            task = "expired"
        yield "Quarantine", replace(s, job=task, phase="broker", session=0)
    if s.phase == "broker":
        yield "FenceMetadata", replace(s, phase="sealed", lease=int(fault == "skip_fence"),
                                       ticket=1 if fault == "reuse_credential" else s.rid)
    if s.phase == "sealed" or (s.phase == "staged" and fault == "early_publish"):
        yield "PublishSuspended", replace(s, phase="suspended")
    if s.phase == "suspended":
        yield "Resume", replace(s, phase="active", gate=True)
    if s.crashes < 2:
        phase = "held" if s.phase in ("staged", "broker", "sealed") else s.phase
        yield "Crash", replace(s, phase=phase, crashes=s.crashes + 1,
                               rid=0 if fault == "lose_identity" and s.crashes else s.rid,
                               gate=s.gate or fault == "lose_hold")
    if s.worker:
        yield "OldDispatch", replace(s, worker=False, flight=True)
        yield "WorkerStopped", replace(s, worker=False)
    if s.flight:
        yield "OldLands", replace(s, flight=False, effects=s.effects + 1)
        yield "OldFailed", replace(s, flight=False)
    if s.phase == "active" and s.job == "held":
        if s.review == 1:
            yield "Inspect", replace(s, review=s.rid)
        if ((s.review == s.rid or fault == "stale_review")
                and (not s.worker or fault == "ignore_worker")
                and (not s.flight or fault == "ignore_flight")
                and (not s.effects or fault == "ignore_effect")):
            yield "Retry", replace(s, job="retried")
    if s.job == "retried":
        yield "RetryLands", replace(s, effects=s.effects + 1, job="done")


def restore_error(s, t):
    if ((s.rid == 2 and t.rid != 2) or t.clock < s.clock or t.floor < s.floor
            or (s.evicted and not t.evicted)
            or (s.phase == "held" and t.phase == "staged" and
                (s.worker, s.flight, s.effects) != (t.worker, t.flight, t.effects))):
        return "RestorePreservation"
    if (t.effects > 1 or (t.gate and t.phase not in ("live", "cut", "active"))
            or (t.later and not t.indexed)):
        return "RestoreSafety"
    if t.phase in ("active", "suspended"):
        if (t.slot != 2 or t.ticket != 2 or t.floor < 2 or t.session or t.lease or not t.evicted
                or t.job not in ("held", "retried", "done")
                or (t.job != "held" and (t.review != 2 or t.phase != "active"))):
            return "RestoreSafety"
    return None


def restore_search(fault=None):
    seen = {Image()}
    todo = deque([(Image(), ())])
    edges = 0
    while todo:
        s, trace = todo.popleft()
        for action, t in restore_steps(s, fault):
            edges += 1
            error = restore_error(s, t)
            if error:
                return error, trace + (action,)
            if t not in seen:
                seen.add(t)
                todo.append((t, trace + (action,)))
    assert all(any(s.phase == p and s.crashes == 2 for s in seen)
               for p in ("live", "cut", "held", "staged", "broker", "sealed", "suspended", "active"))
    for kind in ("queued", "claimed"):
        reopened = [s for s in seen if s.phase == "active" and s.origin == kind and s.gate]
        assert any(s.flight and s.job == "held" for s in reopened)
        assert any(s.effects == 1 and s.job == "done" and s.later for s in reopened)
    print(f"Restore: {len(seen)} states, {edges} transitions, both origins resumed and retried")
    return None


def check_restore():
    if restore_search():
        raise RuntimeError("Restore model failed")
    faults = ("skip_queued", "skip_fence", "reuse_credential", "early_publish", "lose_hold",
              "rewind_io", "ignore_worker", "ignore_flight", "ignore_effect", "mixed_slot",
              "lose_identity", "stale_review", "pass_first", "lose_index", "reuse_floor")
    for fault in faults:
        result = restore_search(fault)
        expected = ("RestorePreservation" if fault in ("lose_identity", "rewind_io", "reuse_floor")
                    else "RestoreSafety")
        if not result or result[0] != expected:
            raise RuntimeError((fault, result))
        print(f"CAUGHT {fault} -> {expected}: {' -> '.join(result[1])}")
    print(f"PASS: {len(faults)}/{len(faults)} restore mutations caught")



if __name__ == "__main__":
    check_restore()
    sys.exit(main())
