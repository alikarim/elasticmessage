CREATE TABLE activation (
    room_id TEXT PRIMARY KEY REFERENCES anchor(room_id),
    incarnation TEXT NOT NULL,
    phase TEXT NOT NULL CHECK(phase IN ('creating','active','recovering','restore_hold')),
    next_lease INTEGER NOT NULL CHECK(next_lease BETWEEN 1 AND 9007199254740992),
    recovery_cut_ms INTEGER CHECK(recovery_cut_ms >= 0),
    unknown_downtime INTEGER NOT NULL CHECK(unknown_downtime IN (0,1))
) STRICT;
CREATE TABLE epoch_floor (
    participant_id TEXT PRIMARY KEY REFERENCES participants,
    last_reserved INTEGER NOT NULL CHECK(last_reserved BETWEEN 0 AND 9007199254740991)
) STRICT;
CREATE TABLE operations (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    room_id TEXT NOT NULL REFERENCES activation,
    account_key BLOB NOT NULL CHECK(length(account_key)=32),
    actor_key BLOB NOT NULL CHECK(length(actor_key)=32),
    method TEXT NOT NULL CHECK(method IN (
        'participant.register','participant.retire','participant.grants','session.open',
        'session.ref','session.state','session.end','session.evict','system.expire',
        'request.retry','request.close','reconciliation.note','request.checked')),
    operation_id TEXT NOT NULL CHECK(length(operation_id) BETWEEN 1 AND 80
        AND instr(operation_id,char(0))=0),
    hash_version INTEGER NOT NULL CHECK(hash_version=1),
    request_hash BLOB NOT NULL CHECK(length(request_hash)=32),
    recovered INTEGER NOT NULL DEFAULT 0 CHECK(recovered IN (0,1)),
    prepared_ms INTEGER NOT NULL CHECK(prepared_ms>=0),
    state TEXT NOT NULL CHECK(state IN (
        'Prepared','BrokerApplied','MetadataCommitted','Confirmed','Aborted','Reconciliation')),
    -- Typed target and preimage with allocation, actual elapsed cut and policy revision.
    intent BLOB CHECK(length(intent) BETWEEN 1 AND 16384),
    -- The positive broker witness, never a message body.
    witness BLOB CHECK(length(witness) BETWEEN 1 AND 2048),
    -- Fixed, validated, immutable resource binding used to reauthorize even after compaction.
    binding BLOB NOT NULL CHECK(length(binding) BETWEEN 1 AND 512),
    status INTEGER CHECK(status IN (200,403,409)),
    result BLOB CHECK(length(result) BETWEEN 1 AND 2048),
    UNIQUE(room_id,actor_key,method,operation_id),
    UNIQUE(room_id,operation_id),
    CHECK((state IN ('MetadataCommitted','Confirmed','Aborted') AND status IS NOT NULL AND result IS NOT NULL)
        OR (state IN ('Prepared','BrokerApplied','Reconciliation') AND status IS NULL AND result IS NULL)),
    CHECK(state IN ('Confirmed','Aborted') OR intent IS NOT NULL),
    CHECK(state NOT IN ('BrokerApplied','MetadataCommitted') OR witness IS NOT NULL)
) STRICT;
CREATE INDEX account_usage ON operations(room_id,account_key);
CREATE UNIQUE INDEX single_pending ON operations(room_id)
    WHERE state NOT IN ('Confirmed','Aborted');
-- Expiry children contain exact immutable fences. The worker bounds the set by the live-lease cap.
CREATE TABLE expiry_targets (
    op INTEGER NOT NULL REFERENCES operations(seq),
    session_id TEXT NOT NULL REFERENCES leases(session_id),
    lease_id INTEGER NOT NULL CHECK(lease_id BETWEEN 1 AND 9007199254740991),
    epoch INTEGER NOT NULL CHECK(epoch BETWEEN 1 AND 9007199254740991),
    PRIMARY KEY(op,session_id)
) STRICT;
-- Decision event in the same metadata transaction as its terminal outcome.
CREATE TABLE decision_audit (
    op INTEGER PRIMARY KEY REFERENCES operations(seq),
    obligation_id TEXT NOT NULL,
    attempt INTEGER NOT NULL CHECK(attempt>=1),
    findings_total INTEGER NOT NULL CHECK(findings_total>=0),
    snapshot_hash BLOB NOT NULL CHECK(length(snapshot_hash)=32),
    proof_kind TEXT NOT NULL CHECK(proof_kind IN ('dedup','quiescent_then_absent','none')),
    proof_digest BLOB CHECK(length(proof_digest)=32),
    recorded_ms INTEGER NOT NULL CHECK(recorded_ms>=0),
    CHECK((proof_kind='none')=(proof_digest IS NULL))
) STRICT;
PRAGMA user_version=2;
