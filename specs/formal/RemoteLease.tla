---------------------------- MODULE RemoteLease ----------------------------
(*
 * Stage 6 formal model for Elastic Message remote servers (specs/remote-servers.md).
 *
 * All eight safety invariants are state-derived and evaluated by independent
 * observer predicates (never sharing implementation guards). Clock monotonicity
 * (now' >= now /\ realNow' >= realNow) is checked as an explicit action property.
 *
 * Explicitly models:
 *  - Persistent participant ownership (partOwner) decoupled from sessions and leases
 *  - Two-store crash-consistent registration (meta.db journal <-> em.db)
 *  - Strict half-open lease deadlines (valid iff now < leaseExpires; expired at now >= leaseExpires)
 *  - Parameterized RestartGrace extending valid known-downtime restarts
 *  - Strictly monotonic physical time with offset-bounded unknown-downtime jumps
 *  - Independent unknown-downtime eviction postcondition for both online and disconnected leases
 *  - Independent in-flight external execution (inFlight) outliving host termination
 *  - SafeRetry temporal ordering: NoPriorEffect established AFTER NoOutstandingExecution
 *)
EXTENDS Integers, FiniteSets

CONSTANTS
    MaxEpoch,
    MaxAttempt,
    MaxTime,
    EvictionTtl,
    RestartGrace

ASSUME MaxEpoch >= 2 /\ MaxAttempt >= 2 /\ MaxTime >= 4 /\ EvictionTtl >= 2 /\ RestartGrace >= 1

Accounts == {"alice", "bob"}
LeaseStates == {"none", "online", "disconnected", "evicted", "ended"}
ObligationStates == {"open", "accepted", "uncertain", "done", "closed"}
Findings == {"no_evidence_found", "confirmed_not_done", "confirmed_done"}

VARIABLES
    now,                       \* Server monotonic clock (0..MaxTime)
    realNow,                   \* Strictly monotonic physical clock (offset bounded relative to now)
    partOwner,                 \* Persistent participant owner ("alice")
    activeEpoch,               \* Authoritative session generation in meta.db (0..MaxEpoch)
    leaseState,                \* Current lease state in meta.db
    leaseExpires,              \* Persisted server-clock deadline (valid iff now < leaseExpires)
    leaseRealExpires,          \* True physical deadline corresponding to leaseExpires
    evictedEpochs,             \* Subset of 1..MaxEpoch ever ended/evicted/failed-closed
    brokerSession,             \* Active session generation in em.db (0..MaxEpoch)
    brokerOwner,               \* Owner recorded on broker session ("none" | "alice" | "bob")
    recoveryCut,               \* First restart cut, retained across recovery crashes
    journalState,              \* idle, prepared, broker_applied, recovering, recovering_unknown
    journalEpoch,              \* Pending op generation (0..MaxEpoch)
    journalOwner,              \* Pending op owner ("none" | "alice" | "bob")
    hostEpochs,                \* Subset of 1..MaxEpoch still alive locally (may be partitioned zombies)
    hostWork,                  \* Function [1..MaxEpoch -> 0..MaxAttempt]: attempt each live host accepted locally
    inFlight,                  \* Subset of 1..MaxAttempt: external calls already dispatched (outlive host exit!)
    externalEffects,           \* Count (0..MaxAttempt) of non-deduplicated external effects that landed
    oblState,                  \* Obligation state
    oblAttempt,                \* Current obligation attempt (1..MaxAttempt)
    oblOwner,                  \* Responsible participant owner ("alice")
    deliveryAcked,             \* Whether delivery was confirmed (delivery != completion)
    evidenceMode,              \* Latest check-first finding for current attempt
    resolvedAttempt,           \* Attempt number that resolved oblState = "done" (0 until done)
    lastMutEpoch,              \* Epoch of most recent broker mutation (0 if none)
    lastMutValid,              \* Independent observer evaluation (AuthorizedContract) at moment of last mutation
    lastUnknownEvictOk         \* Independent observer: every unknown-downtime restart evicted any live lease

vars == <<
    now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
    brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
    hostEpochs, hostWork, inFlight, externalEffects,
    oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
    resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
>>

Init ==
    /\ now = 0
    /\ realNow = 0
    /\ partOwner = "alice"
    /\ activeEpoch = 0
    /\ leaseState = "none"
    /\ leaseExpires = 0
    /\ leaseRealExpires = 0
    /\ evictedEpochs = {}
    /\ brokerSession = 0
    /\ brokerOwner = "none"
    /\ journalState = "idle"
    /\ recoveryCut = 0
    /\ journalEpoch = 0
    /\ journalOwner = "none"
    /\ hostEpochs = {}
    /\ hostWork = [e \in 1..MaxEpoch |-> 0]
    /\ inFlight = {}
    /\ externalEffects = 0
    /\ oblState = "open"
    /\ oblAttempt = 1
    /\ oblOwner = "alice"
    /\ deliveryAcked = FALSE
    /\ evidenceMode = "none"
    /\ resolvedAttempt = 0
    /\ lastMutEpoch = 0
    /\ lastMutValid = TRUE
    /\ lastUnknownEvictOk = TRUE

\* Implementation enforcement guard for broker mutations by epoch e.
ValidActive(e) ==
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
    /\ e \notin evictedEpochs
    /\ brokerSession = e
    /\ leaseState = "online"
    /\ now < leaseExpires

\* Independent specification observer (never delegates to ValidActive so weakening
\* ValidActive is detected independently).
AuthorizedContract(e) ==
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
    /\ e \notin evictedEpochs
    /\ brokerSession = e
    /\ leaseState = "online"
    /\ now < leaseExpires
    /\ realNow < leaseRealExpires

\* Step 1 of two-store session.open: prepare journal entry in meta.db.
PrepareOpen(acct) ==
    /\ acct \in Accounts
    /\ acct = partOwner
    /\ journalState = "idle"
    /\ leaseState \in {"none", "evicted", "ended"}
    /\ activeEpoch < MaxEpoch
    /\ journalState' = "prepared"
    /\ journalEpoch' = activeEpoch + 1
    /\ journalOwner' = acct
    /\ leaseExpires' = now + EvictionTtl
    /\ leaseRealExpires' = realNow + EvictionTtl
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, recoveryCut, evictedEpochs,
        brokerSession, brokerOwner, hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Step 2 of two-store session.open: write session to em.db.
BrokerApplyOpen ==
    /\ journalState = "prepared"
    /\ brokerSession' = journalEpoch
    /\ brokerOwner' = journalOwner
    /\ journalState' = "broker_applied"
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        journalEpoch, journalOwner, recoveryCut, hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Step 3 of two-store session.open: commit lease and ownership in meta.db.
CommitOpen ==
    /\ journalState = "broker_applied"
    /\ activeEpoch' = journalEpoch
    /\ leaseState' = "online"
    /\ leaseExpires' = now + EvictionTtl
    /\ leaseRealExpires' = realNow + EvictionTtl
    /\ hostEpochs' = hostEpochs \cup {journalEpoch}
    /\ journalState' = "idle"
    /\ journalEpoch' = 0
    /\ journalOwner' = "none"
    /\ UNCHANGED <<
        now, realNow, partOwner, evictedEpochs, brokerSession, brokerOwner, recoveryCut,
        hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Network partition: host remains alive locally (keeps epoch and hostWork).
NetworkDisconnect ==
    /\ journalState = "idle"
    /\ leaseState = "online"
    /\ leaseState' = "disconnected"
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Host heartbeat: renews only if generation matches activeEpoch and lease is strictly unexpired (now < leaseExpires).
Heartbeat(e) ==
    /\ e \in hostEpochs
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
    /\ e \notin evictedEpochs
    /\ leaseState \in {"online", "disconnected"}
    /\ now < leaseExpires
    /\ leaseState' = "online"
    /\ leaseExpires' = now + EvictionTtl
    /\ leaseRealExpires' = realNow + EvictionTtl
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Explicit host exit: terminates local host process, but does NOT cancel already inFlight external requests!
SessionEnd(e) ==
    /\ e \in hostEpochs
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
    /\ leaseState \in {"online", "disconnected"}
    /\ leaseState' = "ended"
    /\ evictedEpochs' = evictedEpochs \cup {e}
    /\ brokerSession' = 0
    /\ brokerOwner' = "none"
    /\ hostEpochs' = hostEpochs \ {e}
    /\ hostWork' = [hostWork EXCEPT ![e] = 0]
    /\ oblState' = IF oblState = "accepted" THEN "uncertain" ELSE oblState
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseExpires, leaseRealExpires,
        journalState, journalEpoch, journalOwner, recoveryCut,
        inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Local host crashes silently without sending session.end (inFlight external calls still survive!).
HostSilentCrash(e) ==
    /\ e \in hostEpochs
    /\ hostEpochs' = hostEpochs \ {e}
    /\ hostWork' = [hostWork EXCEPT ![e] = 0]
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Monotonic clock tick: lease expires at exact deadline (nextNow >= leaseExpires).
TickClock ==
    /\ journalState = "idle"
    /\ now < MaxTime
    /\ LET nextNow == now + 1
           nextReal == realNow + 1
           expired == leaseState \in {"online", "disconnected"} /\ nextNow >= leaseExpires
       IN
        /\ now' = nextNow
        /\ realNow' = nextReal
        /\ leaseState' = IF expired THEN "evicted" ELSE leaseState
        /\ evictedEpochs' = IF expired THEN evictedEpochs \cup {activeEpoch} ELSE evictedEpochs
        /\ brokerSession' = IF expired THEN 0 ELSE brokerSession
        /\ brokerOwner' = IF expired THEN "none" ELSE brokerOwner
        /\ oblState' = IF expired /\ oblState = "accepted" THEN "uncertain" ELSE oblState
    /\ UNCHANGED <<
        partOwner, activeEpoch, leaseExpires, leaseRealExpires,
        journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Server crash and restart:
\* - downtimeKnown = TRUE: leases with nextNow >= leaseExpires expire; strictly valid leases
\*   extend to at least nextNow + RestartGrace.
\* - downtimeKnown = FALSE: offset-bounded monotonic physical clock advance; ALL previously live
\*   leases (online or disconnected) MUST fail closed (evicted).
ServerCrashRestart(downtimeKnown, advance) ==
    /\ now + advance <= MaxTime
    /\ LET nextNow == now + advance
           nextReal == IF downtimeKnown THEN realNow + advance
                       ELSE IF realNow - now < EvictionTtl THEN now + EvictionTtl ELSE realNow
           pending == journalState \in {"broker_applied", "recovering", "recovering_unknown"}
           phase == IF ~downtimeKnown \/ journalState = "recovering_unknown"
                    THEN "recovering_unknown" ELSE "recovering"
           firstCut == IF journalState = "broker_applied" THEN nextNow ELSE recoveryCut
           burned == journalState = "prepared"
           hadLive == leaseState \in {"online", "disconnected"}
           expired == hadLive /\ (~downtimeKnown \/ nextNow >= leaseExpires)
           stillValid == hadLive /\ downtimeKnown /\ nextNow < leaseExpires
           graceDelta == IF stillValid /\ leaseExpires < nextNow + RestartGrace
                         THEN (nextNow + RestartGrace) - leaseExpires ELSE 0
           nextLeaseState == IF expired THEN "evicted" ELSE leaseState
       IN
        /\ now' = nextNow
        /\ realNow' = nextReal
        /\ activeEpoch' = IF burned THEN journalEpoch ELSE activeEpoch
        /\ recoveryCut' = IF pending THEN firstCut ELSE 0
        /\ journalState' = IF pending THEN phase ELSE "idle"
        /\ journalEpoch' = IF pending THEN journalEpoch ELSE 0
        /\ journalOwner' = IF pending THEN journalOwner ELSE "none"
        /\ leaseState' = IF burned THEN "ended" ELSE nextLeaseState
        /\ evictedEpochs' = IF expired THEN evictedEpochs \cup {activeEpoch} ELSE evictedEpochs
        /\ leaseExpires' = leaseExpires + graceDelta
        /\ leaseRealExpires' = leaseRealExpires + graceDelta
        /\ brokerSession' = IF expired THEN 0 ELSE brokerSession
        /\ brokerOwner' = IF expired THEN "none" ELSE brokerOwner
        /\ oblState' = IF expired /\ oblState = "accepted" THEN "uncertain" ELSE oblState
        /\ lastUnknownEvictOk' = IF (~downtimeKnown /\ hadLive) THEN (nextLeaseState = "evicted") ELSE lastUnknownEvictOk
    /\ UNCHANGED <<
        partOwner, hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Match the exact positive witness. Until this action completes, admission
\* remains closed. A crash here re-enters ServerCrashRestart.
FinishRecovery ==
    /\ journalState \in {"recovering", "recovering_unknown"}
    /\ brokerSession = journalEpoch
    /\ brokerOwner = journalOwner
    /\ LET expired == journalState = "recovering_unknown" \/ now >= leaseExpires
           grace == IF ~expired /\ recoveryCut + RestartGrace > leaseExpires
                    THEN recoveryCut + RestartGrace - leaseExpires ELSE 0
       IN
        /\ activeEpoch' = journalEpoch
        /\ leaseState' = IF expired THEN "evicted" ELSE "online"
        /\ leaseExpires' = leaseExpires + grace
        /\ leaseRealExpires' = leaseRealExpires + grace
        /\ brokerSession' = IF expired THEN 0 ELSE brokerSession
        /\ brokerOwner' = IF expired THEN "none" ELSE brokerOwner
        /\ evictedEpochs' = IF expired THEN evictedEpochs \cup {journalEpoch} ELSE evictedEpochs
        /\ hostEpochs' = IF expired THEN hostEpochs ELSE hostEpochs \cup {journalEpoch}
    /\ journalState' = "idle"
    /\ journalEpoch' = 0
    /\ journalOwner' = "none"
    /\ recoveryCut' = 0
    /\ UNCHANGED <<now, realNow, partOwner, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk>>

\* Delivery confirmation (does NOT complete the obligation).
DeliverAck(e) ==
    /\ e \in hostEpochs
    /\ ValidActive(e)
    /\ oblState = "open"
    /\ ~deliveryAcked
    /\ deliveryAcked' = TRUE
    /\ lastMutEpoch' = e
    /\ lastMutValid' = AuthorizedContract(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, evidenceMode, resolvedAttempt, lastUnknownEvictOk
       >>

\* Accept obligation after confirmed delivery; host locally remembers it owns oblAttempt.
AcceptTask(e) ==
    /\ e \in hostEpochs
    /\ ValidActive(e)
    /\ oblState = "open"
    /\ deliveryAcked
    /\ oblState' = "accepted"
    /\ hostWork' = [hostWork EXCEPT ![e] = oblAttempt]
    /\ lastMutEpoch' = e
    /\ lastMutValid' = AuthorizedContract(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode, resolvedAttempt, lastUnknownEvictOk
       >>

\* Live host (even if partitioned or evicted!) dispatches an external side effect for its local work.
IssueExternal(e) ==
    /\ e \in hostEpochs
    /\ hostWork[e] > 0
    /\ hostWork[e] \notin inFlight
    /\ inFlight' = inFlight \cup {hostWork[e]}
    /\ hostWork' = [hostWork EXCEPT ![e] = 0]
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* An already-issued external request lands at the external target (independent of host or broker liveness!).
ExternalLands(a) ==
    /\ a \in inFlight
    /\ externalEffects < MaxAttempt
    /\ inFlight' = inFlight \ {a}
    /\ externalEffects' = externalEffects + 1
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Authoritative external cancellation/failure clears an in-flight call without producing an effect.
ExternalFailedCleanly(a) ==
    /\ a \in inFlight
    /\ inFlight' = inFlight \ {a}
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Complete obligation for the current attempt on a valid active lease after the external effect succeeded.
CompleteTask(e, a) ==
    /\ e \in hostEpochs
    /\ a \in 1..MaxAttempt
    /\ ValidActive(e)
    /\ a = oblAttempt
    /\ oblState = "accepted"
    /\ externalEffects >= 1
    /\ oblState' = "done"
    /\ evidenceMode' = "confirmed_done"
    /\ resolvedAttempt' = a
    /\ lastMutEpoch' = e
    /\ lastMutValid' = AuthorizedContract(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, lastUnknownEvictOk
       >>

\* Check-first finding reported by debtor on a valid active lease for current attempt.
\* - confirmed_done requires externalEffects >= 1
\* - confirmed_not_done requires externalEffects = 0 AFTER NoOutstandingExecution holds
\*   (inFlight = {} /\ no zombie host holds unissued work). Checking earlier yields no_evidence_found only.
ReportFinding(e, a, f) ==
    /\ e \in hostEpochs
    /\ a \in 1..MaxAttempt
    /\ f \in Findings
    /\ ValidActive(e)
    /\ a = oblAttempt
    /\ oblState = "uncertain"
    /\ (f = "confirmed_done" => externalEffects >= 1)
    /\ (f = "confirmed_not_done" => (externalEffects = 0 /\ inFlight = {} /\ (\A h \in hostEpochs : hostWork[h] = 0)))
    /\ evidenceMode' = f
    /\ oblState' = IF f = "confirmed_done" THEN "done" ELSE "uncertain"
    /\ resolvedAttempt' = IF f = "confirmed_done" THEN a ELSE resolvedAttempt
    /\ lastMutEpoch' = e
    /\ lastMutValid' = AuthorizedContract(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, lastUnknownEvictOk
       >>

\* Authorized operator retry requires SafeRetry:
\*   NoPriorEffect (evidenceMode = "confirmed_not_done")
\*   AND NoOutstandingExecution (no live host still holding unissued work AND no inFlight external calls).
OperatorRetry ==
    /\ journalState = "idle"
    /\ oblState = "uncertain"
    /\ oblAttempt < MaxAttempt
    /\ evidenceMode = "confirmed_not_done"
    /\ (\A e \in hostEpochs : hostWork[e] = 0)
    /\ inFlight = {}
    /\ oblAttempt' = oblAttempt + 1
    /\ oblState' = "open"
    /\ deliveryAcked' = FALSE
    /\ evidenceMode' = "none"
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblOwner, resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Authorized operator closes an unresolved uncertain obligation.
OperatorClose ==
    /\ journalState = "idle"
    /\ oblState = "uncertain"
    /\ oblState' = "closed"
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner, recoveryCut,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid, lastUnknownEvictOk
       >>

\* Non-overlapping restart branches match Python's exact transition set.
Next ==
    \/ \E acct \in Accounts : PrepareOpen(acct)
    \/ BrokerApplyOpen
    \/ CommitOpen
    \/ FinishRecovery
    \/ NetworkDisconnect
    \/ \E e \in 1..MaxEpoch : Heartbeat(e)
    \/ \E e \in 1..MaxEpoch : SessionEnd(e)
    \/ \E e \in 1..MaxEpoch : HostSilentCrash(e)
    \/ TickClock
    \/ \E adv \in {0, 1, 2} : ServerCrashRestart(TRUE, adv)
    \/ ServerCrashRestart(FALSE, 0)
    \/ \E e \in 1..MaxEpoch : DeliverAck(e)
    \/ \E e \in 1..MaxEpoch : AcceptTask(e)
    \/ \E e \in 1..MaxEpoch : IssueExternal(e)
    \/ \E a \in 1..MaxAttempt : ExternalLands(a)
    \/ \E a \in 1..MaxAttempt : ExternalFailedCleanly(a)
    \/ \E e \in 1..MaxEpoch, a \in 1..MaxAttempt : CompleteTask(e, a)
    \/ \E e \in 1..MaxEpoch, a \in 1..MaxAttempt, f \in Findings : ReportFinding(e, a, f)
    \/ OperatorRetry
    \/ OperatorClose

VARIABLE image
Spec == (Init /\ image = 0) /\ [][Next /\ UNCHANGED image]_<<vars,image>>

(* --- Eight State-Derived Safety Invariants + Clock Monotonicity Property --- *)

Inv_ObligationNeverVanishes ==
    oblState \in ObligationStates /\ oblOwner = "alice"

Inv_NoStaleEpochMutation ==
    lastMutEpoch = 0 \/ lastMutValid

Inv_NoDuplicateExternalEffect ==
    externalEffects <= 1

Inv_DeliveryNotCompletion ==
    (oblState = "done") => (evidenceMode = "confirmed_done" /\ externalEffects >= 1)

Inv_NoStaleAttemptResolution ==
    (oblState = "done") => (resolvedAttempt = oblAttempt)

Inv_NoAuthorityInheritance ==
    partOwner = "alice" /\ brokerOwner \in {"none", "alice"}

Inv_NoExpiredResurrection ==
    /\ ~(leaseState \in {"online", "disconnected"} /\ activeEpoch \in evictedEpochs)
    /\ (leaseState \in {"online", "disconnected"}) => (now < leaseExpires /\ realNow < leaseRealExpires)
    /\ lastUnknownEvictOk

Inv_NoOrphanedBrokerSession ==
    (journalState = "idle") =>
        (brokerSession = IF leaseState \in {"online", "disconnected"} THEN activeEpoch ELSE 0)

Prop_Recovery ==
    [][(journalState \in {"recovering","recovering_unknown"}) =>
        IF journalState' # "idle" THEN
            /\ recoveryCut' = recoveryCut
            /\ journalEpoch' = journalEpoch
            /\ (journalState = "recovering_unknown" => journalState' = "recovering_unknown")
        ELSE
            /\ activeEpoch' = journalEpoch
            /\ IF journalState = "recovering_unknown" \/ now >= leaseExpires
               THEN leaseState' = "evicted" /\ brokerSession' = 0
               ELSE leaseState' = "online" /\ brokerSession' = journalEpoch]_vars

Prop_MonotonicClocks ==
    [][now' >= now /\ realNow' >= realNow]_vars

\* Second configuration. Freeze the restart model and explore the cut
\* between two generations. Worker and I/O state live outside the image.
RestoreInit ==
    image = [phase |-> "live", origin |-> "queued", job |-> "queued",
             gate |-> TRUE, rid |-> 0, ticket |-> 1, lease |-> 1, session |-> 1,
             floor |-> 1, clock |-> 1, evicted |-> {}, slot |-> 1,
             review |-> 1, worker |-> FALSE, flight |-> FALSE,
             effects |-> 0, later |-> FALSE, indexed |-> FALSE, crashes |-> 0]

Capture ==
    /\ image.phase = "live"
    /\ \E kind \in {"queued","claimed"} :
        image' = [image EXCEPT !.origin = kind, !.job = kind, !.phase = "cut"]

AfterCut ==
    /\ image.phase = "cut"
    /\ \/ /\ image.job # "accepted"
          /\ image' = [image EXCEPT !.job = "accepted", !.worker = TRUE]
       \/ /\ ~image.later
          /\ image' = [image EXCEPT !.later = TRUE, !.indexed = TRUE]

BeginRestore ==
    /\ image.phase = "cut"
    /\ image' = [image EXCEPT !.phase = "held", !.rid = 2, !.gate = FALSE,
                 !.clock = 2, !.floor = 2, !.evicted = {1}]

RestoreFromBackup ==
    /\ image.phase = "held"
    /\ image' = [image EXCEPT !.phase = "staged", !.job = image.origin,
                 !.session = 1, !.lease = 1, !.slot = 2]

Quarantine ==
    /\ image.phase = "staged"
    /\ image' = [image EXCEPT !.phase = "broker", !.job = "held", !.session = 0]

FenceMetadata ==
    /\ image.phase = "broker"
    /\ image' = [image EXCEPT !.lease = 0, !.ticket = image.rid, !.phase = "sealed"]

PublishSuspended ==
    /\ image.phase = "sealed"
    /\ image' = [image EXCEPT !.phase = "suspended"]

Resume ==
    /\ image.phase = "suspended"
    /\ image' = [image EXCEPT !.phase = "active", !.gate = TRUE]

RestoreCrash ==
    /\ image.crashes < 2
    /\ image' = [image EXCEPT !.crashes = @ + 1,
        !.phase = IF @ \in {"staged","broker","sealed"} THEN "held" ELSE @]

Outside ==
    \/ /\ image.worker
       /\ image' = [image EXCEPT !.worker = FALSE, !.flight = TRUE]
    \/ /\ image.worker
       /\ image' = [image EXCEPT !.worker = FALSE]
    \/ /\ image.flight
       /\ image' = [image EXCEPT !.flight = FALSE, !.effects = @ + 1]
    \/ /\ image.flight
       /\ image' = [image EXCEPT !.flight = FALSE]

FreshDecision ==
    /\ image.phase = "active" /\ image.job = "held"
    /\ \/ /\ image.review = 1
          /\ image' = [image EXCEPT !.review = image.rid]
       \/ /\ image.review = image.rid
          /\ ~image.worker
          /\ ~image.flight
          /\ image.effects = 0
          /\ image' = [image EXCEPT !.job = "retried"]

RetryLands ==
    /\ image.job = "retried"
    /\ image' = [image EXCEPT !.job = "done", !.effects = @ + 1]

RestoreNext ==
    Capture \/ AfterCut \/ BeginRestore \/ RestoreFromBackup \/ Quarantine
    \/ FenceMetadata \/ PublishSuspended \/ Resume \/ RestoreCrash \/ Outside
    \/ FreshDecision \/ RetryLands

RestoreSpec ==
    (Init /\ RestoreInit) /\ [][RestoreNext /\ UNCHANGED vars]_<<vars,image>>

RestoreSafety ==
    /\ image.effects <= 1
    /\ (image.gate => image.phase \in {"live","cut","active"})
    /\ (image.later => image.indexed)
    /\ (image.phase \in {"suspended","active"} =>
        /\ image.slot = 2 /\ image.ticket = 2 /\ image.floor >= 2
        /\ image.session = 0 /\ image.lease = 0 /\ 1 \in image.evicted
        /\ image.job \in {"held","retried","done"}
        /\ (image.job # "held" => image.review = 2 /\ image.phase = "active"))

RestorePreservation ==
    [][ /\ (image.rid = 2 => image'.rid = 2)
        /\ image'.clock >= image.clock /\ image'.floor >= image.floor
        /\ image.evicted \subseteq image'.evicted
        /\ ((image.phase = "held" /\ image'.phase = "staged") =>
            UNCHANGED <<image.worker, image.flight, image.effects>>)
      ]_image
=============================================================================
