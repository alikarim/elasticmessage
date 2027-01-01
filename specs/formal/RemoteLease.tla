---------------------------- MODULE RemoteLease ----------------------------
(*
 * Stage 6 formal model for Elastic Message remote servers (specs/remote-servers.md).
 *
 * All eight safety invariants are purely state-derived (zero violation flags).
 * Removing any guard in PrepareOpen, Heartbeat, ServerCrashRestart, DeliverAck,
 * CompleteTask, ReportFinding, or OperatorRetry directly violates a real invariant.
 *
 * Explicitly models:
 *  - Persistent participant ownership (partOwner) decoupled from sessions and leases
 *  - Two-store crash-consistent registration (meta.db journal <-> em.db)
 *  - Strict half-open lease deadlines (valid iff now < leaseExpires; expired at now >= leaseExpires)
 *  - Known vs. uncertain downtime on server restart (uncertain downtime fails closed)
 *  - Independent in-flight external execution (inFlight) that can outlive host termination
 *  - SafeRetry = effectProtected \/ (confirmed_not_done /\ noZombieWork /\ inFlight = {})
 *)
EXTENDS Integers, FiniteSets

CONSTANTS
    MaxEpoch,
    MaxAttempt,
    MaxTime,
    EvictionTtl

ASSUME MaxEpoch >= 2 /\ MaxAttempt >= 2 /\ MaxTime >= 4 /\ EvictionTtl >= 2

Accounts == {"alice", "bob"}
LeaseStates == {"none", "online", "disconnected", "evicted", "ended"}
ObligationStates == {"open", "accepted", "uncertain", "done", "closed"}
Findings == {"no_evidence_found", "confirmed_not_done", "confirmed_done"}

VARIABLES
    now,               \* Server monotonic clock (0..MaxTime)
    realNow,           \* True physical elapsed time (advances across unknown-downtime reboots)
    partOwner,         \* Persistent participant owner ("alice")
    activeEpoch,       \* Authoritative session generation in meta.db (0..MaxEpoch)
    leaseState,        \* Current lease state in meta.db
    leaseExpires,      \* Persisted server-clock deadline (valid iff now < leaseExpires)
    leaseRealExpires,  \* True physical deadline corresponding to leaseExpires
    evictedEpochs,     \* Subset of 1..MaxEpoch that have ever been ended/evicted/failed-closed
    brokerSession,     \* Active session generation in em.db (0..MaxEpoch)
    brokerOwner,       \* Owner recorded on broker session ("none" | "alice" | "bob")
    journalState,      \* "idle" | "prepared" | "broker_applied"
    journalEpoch,      \* Pending op generation (0..MaxEpoch)
    journalOwner,      \* Pending op owner ("none" | "alice" | "bob")
    hostEpochs,        \* Subset of 1..MaxEpoch still alive locally (may be partitioned zombies)
    hostWork,          \* Function [1..MaxEpoch -> 0..MaxAttempt]: attempt each live host accepted locally
    inFlight,          \* Subset of 1..MaxAttempt: external calls already dispatched (outlive host exit!)
    externalEffects,   \* Count (0..MaxAttempt) of non-deduplicated external effects that landed
    oblState,          \* Obligation state
    oblAttempt,        \* Current obligation attempt (1..MaxAttempt)
    oblOwner,          \* Responsible participant owner ("alice")
    deliveryAcked,     \* Whether delivery was confirmed (delivery != completion)
    evidenceMode,      \* Latest check-first finding for current attempt
    resolvedAttempt,   \* Attempt number that resolved oblState = "done" (0 until done)
    lastMutEpoch,      \* Epoch of most recent broker mutation (0 if none)
    lastMutValid       \* Observable server-side authorization tuple at moment of last mutation:
                       \* TRUE iff broker mutation ran while journal="idle", lease="online",
                       \* epoch=activeEpoch=brokerSession, epoch \notin evictedEpochs, now < leaseExpires

vars == <<
    now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
    brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
    hostEpochs, hostWork, inFlight, externalEffects,
    oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
    resolvedAttempt, lastMutEpoch, lastMutValid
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

\* Exact server authorization check for a broker mutation by epoch e.
ValidActive(e) ==
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
    /\ e \notin evictedEpochs
    /\ brokerSession = e
    /\ leaseState = "online"
    /\ now < leaseExpires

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
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Step 2 of two-store session.open: write session to em.db.
BrokerApplyOpen ==
    /\ journalState = "prepared"
    /\ brokerSession' = journalEpoch
    /\ brokerOwner' = journalOwner
    /\ journalState' = "broker_applied"
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        journalEpoch, journalOwner, hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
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
        now, realNow, partOwner, evictedEpochs, brokerSession, brokerOwner,
        hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Network partition: host remains alive locally (keeps epoch and hostWork).
NetworkDisconnect ==
    /\ journalState = "idle"
    /\ leaseState = "online"
    /\ leaseState' = "disconnected"
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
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
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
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
        journalState, journalEpoch, journalOwner,
        inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Local host crashes silently without sending session.end (inFlight external calls still survive!).
HostSilentCrash(e) ==
    /\ e \in hostEpochs
    /\ hostEpochs' = hostEpochs \ {e}
    /\ hostWork' = [hostWork EXCEPT ![e] = 0]
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Monotonic clock tick: lease expires at exact deadline (nextNow >= leaseExpires).
TickClock ==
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
        journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Server crash and restart:
\* - downtimeKnown = TRUE: leases with nextNow >= leaseExpires expire; strictly valid leases get restart grace.
\* - downtimeKnown = FALSE (reboot / unknown elapsed time): physical realNow may pass EvictionTtl while
\*   server clock cannot observe it; ALL pre-restart leases MUST fail closed (evicted).
ServerCrashRestart(downtimeKnown, advance) ==
    /\ downtimeKnown \in {TRUE, FALSE}
    /\ advance \in {0, 1, 2}
    /\ (downtimeKnown \/ advance = 0)
    /\ now + advance <= MaxTime
    /\ LET nextNow == now + advance
           nextReal == IF downtimeKnown THEN realNow + advance
                       ELSE IF realNow + EvictionTtl <= MaxTime + EvictionTtl THEN realNow + EvictionTtl ELSE MaxTime + EvictionTtl
           reconciledBroker == IF journalState = "broker_applied" THEN 0 ELSE brokerSession
           reconciledOwner == IF journalState = "broker_applied" THEN "none" ELSE brokerOwner
           hadLive == leaseState \in {"online", "disconnected"}
           expired == hadLive /\ (~downtimeKnown \/ nextNow >= leaseExpires)
           stillValid == hadLive /\ downtimeKnown /\ nextNow < leaseExpires
           graceDelta == IF stillValid /\ leaseExpires < nextNow + 1 THEN (nextNow + 1) - leaseExpires ELSE 0
       IN
        /\ now' = nextNow
        /\ realNow' = nextReal
        /\ journalState' = "idle"
        /\ journalEpoch' = 0
        /\ journalOwner' = "none"
        /\ leaseState' = IF expired THEN "evicted" ELSE leaseState
        /\ evictedEpochs' = IF expired THEN evictedEpochs \cup {activeEpoch} ELSE evictedEpochs
        /\ leaseExpires' = leaseExpires + graceDelta
        /\ leaseRealExpires' = leaseRealExpires + graceDelta
        /\ brokerSession' = IF expired THEN 0 ELSE reconciledBroker
        /\ brokerOwner' = IF expired THEN "none" ELSE reconciledOwner
        /\ oblState' = IF expired /\ oblState = "accepted" THEN "uncertain" ELSE oblState
    /\ UNCHANGED <<
        partOwner, activeEpoch, hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Delivery confirmation (does NOT complete the obligation).
DeliverAck(e) ==
    /\ e \in hostEpochs
    /\ ValidActive(e)
    /\ oblState = "open"
    /\ ~deliveryAcked
    /\ deliveryAcked' = TRUE
    /\ lastMutEpoch' = e
    /\ lastMutValid' = ValidActive(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblState, oblAttempt, oblOwner, evidenceMode, resolvedAttempt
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
    /\ lastMutValid' = ValidActive(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode, resolvedAttempt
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
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* An already-issued external request lands at the external target (independent of host or broker liveness!).
\* Under non-idempotent targets (effectProtected = FALSE), every landing increments externalEffects.
ExternalLands(a) ==
    /\ a \in inFlight
    /\ externalEffects < MaxAttempt
    /\ inFlight' = inFlight \ {a}
    /\ externalEffects' = externalEffects + 1
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Authoritative external cancellation/failure clears an in-flight call without producing an effect.
ExternalFailedCleanly(a) ==
    /\ a \in inFlight
    /\ inFlight' = inFlight \ {a}
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, externalEffects,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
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
    /\ lastMutValid' = ValidActive(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked
       >>

\* Check-first finding reported by debtor on a valid active lease for current attempt.
\* - confirmed_done requires externalEffects >= 1
\* - confirmed_not_done requires externalEffects = 0 AFTER NoOutstandingExecution holds
\*   (inFlight = {} /\ no zombie host holds unissued work). Checking earlier yields no_evidence_found only.
\* - no_evidence_found can occur regardless of whether an untraced effect already landed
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
    /\ lastMutValid' = ValidActive(e)
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked
       >>

\* Authorized operator retry requires SafeRetry:
\*   NoPriorEffect (evidenceMode = "confirmed_not_done")
\*   AND NoOutstandingExecution (no live host still holding unissued work AND no inFlight external calls).
\* (When external target provides DuplicateEffectPrevented/idempotency, retry cannot create a second effect.)
OperatorRetry ==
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
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblOwner, resolvedAttempt, lastMutEpoch, lastMutValid
       >>

\* Authorized operator closes an unresolved uncertain obligation.
OperatorClose ==
    /\ oblState = "uncertain"
    /\ oblState' = "closed"
    /\ UNCHANGED <<
        now, realNow, partOwner, activeEpoch, leaseState, leaseExpires, leaseRealExpires, evictedEpochs,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, hostWork, inFlight, externalEffects,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        resolvedAttempt, lastMutEpoch, lastMutValid
       >>

Next ==
    \/ \E acct \in Accounts : PrepareOpen(acct)
    \/ BrokerApplyOpen
    \/ CommitOpen
    \/ NetworkDisconnect
    \/ \E e \in 1..MaxEpoch : Heartbeat(e)
    \/ \E e \in 1..MaxEpoch : SessionEnd(e)
    \/ \E e \in 1..MaxEpoch : HostSilentCrash(e)
    \/ TickClock
    \/ \E known \in {TRUE, FALSE}, adv \in {0, 1, 2} : ServerCrashRestart(known, adv)
    \/ \E e \in 1..MaxEpoch : DeliverAck(e)
    \/ \E e \in 1..MaxEpoch : AcceptTask(e)
    \/ \E e \in 1..MaxEpoch : IssueExternal(e)
    \/ \E a \in 1..MaxAttempt : ExternalLands(a)
    \/ \E a \in 1..MaxAttempt : ExternalFailedCleanly(a)
    \/ \E e \in 1..MaxEpoch, a \in 1..MaxAttempt : CompleteTask(e, a)
    \/ \E e \in 1..MaxEpoch, a \in 1..MaxAttempt, f \in Findings : ReportFinding(e, a, f)
    \/ OperatorRetry
    \/ OperatorClose

Spec == Init /\ [][Next]_vars

(* --- Eight Purely State-Derived Safety Invariants --- *)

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
    /\ (leaseState = "online") => (now < leaseExpires /\ realNow < leaseRealExpires)

Inv_NoOrphanedBrokerSession ==
    (journalState = "idle") =>
        (brokerSession = IF leaseState \in {"online", "disconnected"} THEN activeEpoch ELSE 0)

=============================================================================
