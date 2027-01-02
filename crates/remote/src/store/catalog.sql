CREATE TABLE rooms(
    id TEXT PRIMARY KEY COLLATE BINARY,
    owner TEXT NOT NULL,
    slot TEXT NOT NULL UNIQUE CHECK(length(slot)=14 AND slot NOT GLOB '*[^a-z0-9]*'),
    incarnation TEXT NOT NULL UNIQUE,
    state TEXT NOT NULL CHECK(state IN ('creating','active','suspended','archived','deleted')),
    version INTEGER NOT NULL DEFAULT 0,
    policy INTEGER NOT NULL DEFAULT 0,
    possible_live INTEGER NOT NULL DEFAULT 0 CHECK(possible_live IN (0,1)),
    high INTEGER NOT NULL DEFAULT 0,
    seal TEXT
) STRICT;

CREATE TABLE actions(
    room TEXT NOT NULL REFERENCES rooms,
    operation TEXT NOT NULL,
    actor TEXT NOT NULL,
    digest TEXT NOT NULL,
    method TEXT NOT NULL,
    expected INTEGER NOT NULL,
    target TEXT,
    outcome TEXT,
    PRIMARY KEY(room,operation)
) STRICT;
CREATE UNIQUE INDEX exclusive ON actions(room) WHERE outcome IS NULL;
CREATE TABLE revoked(
    room TEXT NOT NULL REFERENCES rooms,
    kind TEXT NOT NULL,
    target TEXT NOT NULL,
    PRIMARY KEY(room,kind,target)
) STRICT;

CREATE TABLE events(
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    stamp INTEGER NOT NULL,
    slot TEXT,
    version INTEGER,
    count INTEGER NOT NULL
) STRICT;
CREATE TRIGGER capacity BEFORE INSERT ON events
WHEN (SELECT COUNT(*) FROM events)>=65536
BEGIN SELECT RAISE(ABORT,'audit backlog'); END;
PRAGMA user_version=1;
