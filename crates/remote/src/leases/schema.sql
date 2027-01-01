-- One dedicated room. Internal lease numbers must round-trip through JSON.
CREATE TABLE anchor(
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    room_id TEXT NOT NULL UNIQUE,
    boot TEXT NOT NULL,
    elapsed_ms INTEGER NOT NULL CHECK(elapsed_ms>=0),
    broker_ms INTEGER NOT NULL CHECK(broker_ms>=0)
) STRICT;

-- Names stay reserved after retirement. generation is the name reservation
-- counter, independent of the epoch of a running session.
CREATE TABLE participants(
    participant_id TEXT PRIMARY KEY,
    room_id TEXT NOT NULL REFERENCES anchor(room_id),
    name TEXT NOT NULL,
    owner_account_id TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('agent','history')),
    generation INTEGER NOT NULL DEFAULT 1 CHECK(generation>0),
    status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','retired')),
    UNIQUE(room_id,name)
) STRICT;

CREATE TABLE leases(
    lease_id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(lease_id BETWEEN 1 AND 9007199254740991),
    session_id TEXT NOT NULL UNIQUE,
    participant_id TEXT NOT NULL REFERENCES participants,
    generation INTEGER NOT NULL,
    host_id TEXT NOT NULL,
    lease_epoch INTEGER NOT NULL CHECK(lease_epoch BETWEEN 1 AND 9007199254740991),
    heartbeat_ms INTEGER NOT NULL,
    expires_at_broker_ms INTEGER NOT NULL CHECK(expires_at_broker_ms>heartbeat_ms),
    state TEXT NOT NULL CHECK(state IN ('online','disconnected','expired','ended','evicted','unknown')),
    UNIQUE(participant_id,lease_epoch)
) STRICT;
CREATE UNIQUE INDEX one_live ON leases(participant_id) WHERE state IN ('online','disconnected');
CREATE INDEX deadlines ON leases(expires_at_broker_ms) WHERE state IN ('online','disconnected');

CREATE TABLE allow_tasks_from(
    recipient TEXT NOT NULL REFERENCES participants,
    sender TEXT NOT NULL REFERENCES participants,
    first_epoch INTEGER NOT NULL CHECK(first_epoch>0),
    PRIMARY KEY(recipient,sender)
) STRICT;

CREATE TABLE reconciliation(
    note_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES leases(session_id),
    operation_id TEXT NOT NULL,
    obligation_id TEXT NOT NULL,
    attempt INTEGER NOT NULL CHECK(attempt>0),
    received_ms INTEGER NOT NULL,
    note TEXT NOT NULL CHECK(length(note) BETWEEN 1 AND 4000 AND instr(note,char(0))=0)
) STRICT;
CREATE INDEX evidence_for ON reconciliation(obligation_id);
PRAGMA user_version=1;
