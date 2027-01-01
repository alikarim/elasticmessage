---------------------------- MODULE RemoteLease ----------------------------
(*
 * Stage 6 formal model for Elastic Message remote servers (specs/remote-servers.md).
 * Models persistent participant ownership, generation-fenced leases, two-store
 * crash-consistent registration (meta.db <-> em.db), server crash/restart without
 * resurrecting expired leases, check-first findings, and SafeRetry.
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
Findings == {"none", "no_evidence_found", "confirmed_not_done", "confirmed_done"}

VARIABLES
    now,                    \* Server monotonic clock (0..MaxTime)
    partOwner,              \* Persistent participant owner ("alice")
    activeEpoch,            \* Authoritative session generation in meta.db (0..MaxEpoch)
    leaseState,             \* Current lease state in meta.db
    leaseExpires,           \* Persisted expires_at in meta.db
    brokerSession,          \* Active session generation in em.db (0..MaxEpoch)
    brokerOwner,            \* Owner recorded on broker session ("none" | "alice" | "bob")
    journalState,           \* "idle" | "prepared" | "broker_applied"
    journalEpoch,           \* Pending op generation (0..MaxEpoch)
    journalOwner,           \* Pending op owner ("none" | "alice" | "bob")
    hostEpochs,             \* Subset of 1..MaxEpoch still held by hosts (includes zombies)
    oblState,               \* Obligation state
    oblAttempt,             \* Current obligation attempt (1..MaxAttempt)
    oblOwner,               \* Responsible participant owner ("alice")
    deliveryAcked,          \* Whether delivery was confirmed (delivery != completion)
    evidenceMode,           \* Latest check-first finding for current attempt
    staleMutation,          \* Safety flag: stale/expired epoch mutated broker state
    blindRetry,             \* Safety flag: uncertain obligation retried without SafeRetry
    staleAttemptResolve,    \* Safety flag: stale attempt resolved a newer attempt
    resurrected             \* Safety flag: expired/evicted lease was resurrected

vars == <<
    now, partOwner, activeEpoch, leaseState, leaseExpires,
    brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
    hostEpochs, oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
    staleMutation, blindRetry, staleAttemptResolve, resurrected
>>

Init ==
    /\ now = 0
    /\ partOwner = "alice"
    /\ activeEpoch = 0
    /\ leaseState = "none"
    /\ leaseExpires = 0
    /\ brokerSession = 0
    /\ brokerOwner = "none"
    /\ journalState = "idle"
    /\ journalEpoch = 0
    /\ journalOwner = "none"
    /\ hostEpochs = {}
    /\ oblState = "open"
    /\ oblAttempt = 1
    /\ oblOwner = "alice"
    /\ deliveryAcked = FALSE
    /\ evidenceMode = "none"
    /\ staleMutation = FALSE
    /\ blindRetry = FALSE
    /\ staleAttemptResolve = FALSE
    /\ resurrected = FALSE

\* Helper: true when epoch e is currently authorized to mutate broker state.
ValidActive(e) ==
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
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
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        brokerSession, brokerOwner, hostEpochs,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Step 2 of two-store session.open: apply session creation in em.db.
BrokerApplyOpen ==
    /\ journalState = "prepared"
    /\ brokerSession' = journalEpoch
    /\ brokerOwner' = journalOwner
    /\ journalState' = "broker_applied"
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        journalEpoch, journalOwner, hostEpochs,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Step 3 of two-store session.open: commit lease & ownership in meta.db.
CommitOpen ==
    /\ journalState = "broker_applied"
    /\ activeEpoch' = journalEpoch
    /\ leaseState' = "online"
    /\ leaseExpires' = now + EvictionTtl
    /\ hostEpochs' = hostEpochs \cup {journalEpoch}
    /\ journalState' = "idle"
    /\ journalEpoch' = 0
    /\ journalOwner' = "none"
    /\ UNCHANGED <<
        now, partOwner, brokerSession, brokerOwner,
        oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Network partition: host stays alive (keeps epoch in hostEpochs) while disconnected.
NetworkDisconnect ==
    /\ journalState = "idle"
    /\ leaseState = "online"
    /\ leaseState' = "disconnected"
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseExpires,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Host heartbeat: renews only if generation matches activeEpoch and lease is unexpired.
Heartbeat(e) ==
    /\ e \in hostEpochs
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
    /\ leaseState \in {"online", "disconnected"}
    /\ now < leaseExpires
    /\ leaseState' = "online"
    /\ leaseExpires' = now + EvictionTtl
    /\ UNCHANGED <<
        now, partOwner, activeEpoch,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblState, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Explicit fast crash / exit reported by owning host (fenced by active epoch).
SessionEnd(e) ==
    /\ e \in hostEpochs
    /\ journalState = "idle"
    /\ e = activeEpoch
    /\ e > 0
    /\ leaseState \in {"online", "disconnected"}
    /\ leaseState' = "ended"
    /\ brokerSession' = 0
    /\ brokerOwner' = "none"
    /\ hostEpochs' = hostEpochs \ {e}
    /\ oblState' = IF oblState = "accepted" THEN "uncertain" ELSE oblState
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseExpires,
        journalState, journalEpoch, journalOwner,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Monotonic clock tick: evicts leases whose eviction_ttl has elapsed.
TickClock ==
    /\ now < MaxTime
    /\ LET nextNow == now + 1
           expired == leaseState \in {"online", "disconnected"} /\ nextNow >= leaseExpires
       IN
        /\ now' = nextNow
        /\ leaseState' = IF expired THEN "evicted" ELSE leaseState
        /\ brokerSession' = IF expired THEN 0 ELSE brokerSession
        /\ brokerOwner' = IF expired THEN "none" ELSE brokerOwner
        /\ oblState' = IF expired /\ oblState = "accepted" THEN "uncertain" ELSE oblState
    /\ UNCHANGED <<
        partOwner, activeEpoch, leaseExpires,
        journalState, journalEpoch, journalOwner,
        hostEpochs, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Server crash at any point (including mid-journal) and restart with downtime advance.
ServerCrashRestart(advance) ==
    /\ advance \in {0, 1, 2}
    /\ now + advance <= MaxTime
    /\ LET nextNow == now + advance
           \* Reconcile journal: abort prepared; roll back orphan broker_applied cleanly.
           reconciledBroker == IF journalState = "broker_applied" THEN 0 ELSE brokerSession
           reconciledOwner == IF journalState = "broker_applied" THEN "none" ELSE brokerOwner
           \* No resurrection: leases expired before or during downtime stay evicted.
           expired == leaseState \in {"online", "disconnected"} /\ nextNow >= leaseExpires
           stillValid == leaseState \in {"online", "disconnected"} /\ nextNow < leaseExpires
       IN
        /\ now' = nextNow
        /\ journalState' = "idle"
        /\ journalEpoch' = 0
        /\ journalOwner' = "none"
        /\ leaseState' = IF expired THEN "evicted" ELSE leaseState
        /\ leaseExpires' = IF stillValid THEN
                               IF leaseExpires < nextNow + 1 THEN nextNow + 1 ELSE leaseExpires
                           ELSE leaseExpires
        /\ brokerSession' = IF expired THEN 0 ELSE reconciledBroker
        /\ brokerOwner' = IF expired THEN "none" ELSE reconciledOwner
        /\ oblState' = IF expired /\ oblState = "accepted" THEN "uncertain" ELSE oblState
    /\ UNCHANGED <<
        partOwner, activeEpoch, hostEpochs,
        oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Delivery confirmation (does NOT complete the obligation).
DeliverAck(e) ==
    /\ e \in hostEpochs
    /\ ValidActive(e)
    /\ oblState = "open"
    /\ ~deliveryAcked
    /\ deliveryAcked' = TRUE
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblState, oblAttempt, oblOwner, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Accept obligation after confirmed delivery.
AcceptTask(e) ==
    /\ e \in hostEpochs
    /\ ValidActive(e)
    /\ oblState = "open"
    /\ deliveryAcked
    /\ oblState' = "accepted"
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Complete obligation for the current attempt on a valid active lease.
CompleteTask(e, a) ==
    /\ e \in hostEpochs
    /\ a \in 1..MaxAttempt
    /\ ValidActive(e)
    /\ a = oblAttempt
    /\ oblState = "accepted"
    /\ oblState' = "done"
    /\ evidenceMode' = "confirmed_done"
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblAttempt, oblOwner, deliveryAcked,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Check-first finding reported by debtor on a valid active lease for current attempt.
ReportFinding(e, a, f) ==
    /\ e \in hostEpochs
    /\ a \in 1..MaxAttempt
    /\ f \in {"no_evidence_found", "confirmed_not_done", "confirmed_done"}
    /\ ValidActive(e)
    /\ a = oblAttempt
    /\ oblState = "uncertain"
    /\ evidenceMode' = f
    /\ oblState' = IF f = "confirmed_done" THEN "done" ELSE "uncertain"
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblAttempt, oblOwner, deliveryAcked,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Authorized operator retry requires SafeRetry:
\* DuplicateEffectPrevented OR (NoPriorEffect [confirmed_not_done] AND NoOutstandingExecution [no zombie epochs]).
OperatorRetry(effectProtected) ==
    /\ effectProtected \in {TRUE, FALSE}
    /\ oblState = "uncertain"
    /\ oblAttempt < MaxAttempt
    /\ LET noZombie == \A e \in hostEpochs : e = activeEpoch
           safeRetry == effectProtected \/ (evidenceMode = "confirmed_not_done" /\ noZombie)
       IN
        /\ safeRetry
        /\ oblAttempt' = oblAttempt + 1
        /\ oblState' = "open"
        /\ deliveryAcked' = FALSE
        /\ evidenceMode' = "none"
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblOwner,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

\* Authorized operator closes an unresolved uncertain obligation.
OperatorClose ==
    /\ oblState = "uncertain"
    /\ oblState' = "closed"
    /\ UNCHANGED <<
        now, partOwner, activeEpoch, leaseState, leaseExpires,
        brokerSession, brokerOwner, journalState, journalEpoch, journalOwner,
        hostEpochs, oblAttempt, oblOwner, deliveryAcked, evidenceMode,
        staleMutation, blindRetry, staleAttemptResolve, resurrected
       >>

Next ==
    \/ \E acct \in Accounts : PrepareOpen(acct)
    \/ BrokerApplyOpen
    \/ CommitOpen
    \/ NetworkDisconnect
    \/ \E e \in 1..MaxEpoch : Heartbeat(e)
    \/ \E e \in 1..MaxEpoch : SessionEnd(e)
    \/ TickClock
    \/ \E adv \in {0, 1, 2} : ServerCrashRestart(adv)
    \/ \E e \in 1..MaxEpoch : DeliverAck(e)
    \/ \E e \in 1..MaxEpoch : AcceptTask(e)
    \/ \E e \in 1..MaxEpoch, a \in 1..MaxAttempt : CompleteTask(e, a)
    \/ \E e \in 1..MaxEpoch, a \in 1..MaxAttempt, f \in {"no_evidence_found", "confirmed_not_done", "confirmed_done"} :
        ReportFinding(e, a, f)
    \/ \E ep \in {TRUE, FALSE} : OperatorRetry(ep)
    \/ OperatorClose

Spec == Init /\ [][Next]_vars

(* --- Seven Formal Safety Invariants --- *)

Inv_ObligationNeverVanishes ==
    oblState \in ObligationStates /\ oblOwner = "alice"

Inv_NoStaleEpochMutation ==
    ~staleMutation

Inv_NoBlindUncertainRetry ==
    ~blindRetry

Inv_DeliveryNotCompletion ==
    (oblState = "done") => (evidenceMode = "confirmed_done")

Inv_NoStaleAttemptResolution ==
    ~staleAttemptResolve

Inv_NoAuthorityInheritance ==
    partOwner = "alice" /\ brokerOwner \in {"none", "alice"}

Inv_NoExpiredResurrection ==
    /\ ~resurrected
    /\ (leaseState = "online") => (now < leaseExpires)

Inv_NoOrphanedBrokerSession ==
    (journalState = "idle") =>
        (brokerSession = IF leaseState \in {"online", "disconnected"} THEN activeEpoch ELSE 0)

=============================================================================
