BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS launch(
 slot INTEGER PRIMARY KEY CHECK(slot=1), id TEXT UNIQUE NOT NULL,
 phase TEXT NOT NULL CHECK(phase IN ('Prepared','MayHaveSent','Live','Stopping','Stale','Ended')),
 pid INTEGER NOT NULL, started INTEGER NOT NULL, boot TEXT NOT NULL,
 payload TEXT NOT NULL, stop TEXT NOT NULL, epoch INTEGER NOT NULL,
 fence TEXT, cursor TEXT,
 CHECK(phase NOT IN ('Live','Stopping','Stale') OR fence IS NOT NULL)
) STRICT;
CREATE TABLE IF NOT EXISTS mutations(
 seq INTEGER PRIMARY KEY,id TEXT UNIQUE NOT NULL,
 session TEXT NOT NULL, method TEXT NOT NULL, digest TEXT NOT NULL,
 phase TEXT NOT NULL CHECK(phase IN ('Prepared','MayHaveSent','Recorded')),
 payload TEXT, outcome TEXT,
 CHECK((phase='Recorded')=(payload IS NULL AND outcome IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS one_pending ON mutations(session,method) WHERE phase!='Recorded';
CREATE TABLE IF NOT EXISTS actions(
 id TEXT PRIMARY KEY, session TEXT NOT NULL, obligation TEXT NOT NULL,
 attempt INTEGER NOT NULL CHECK(attempt>0),
 phase TEXT NOT NULL CHECK(phase IN ('Granted','Possible','Finished')),
 UNIQUE(obligation,attempt)
) STRICT;
CREATE TABLE IF NOT EXISTS notes(
 id TEXT PRIMARY KEY, action TEXT NOT NULL REFERENCES actions(id),
 digest TEXT NOT NULL, payload TEXT,receipt TEXT,
 phase TEXT NOT NULL CHECK(phase IN ('Prepared','MayHaveSent','Recorded')),
 UNIQUE(action,digest), CHECK((phase='Recorded')=(payload IS NULL AND receipt IS NOT NULL))
) STRICT;
COMMIT;
