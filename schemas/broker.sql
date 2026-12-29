-- Elastic Message broker store, version 3 (SQLite). The broker reads this file; there is no second copy.
-- Times are the broker's clock in seconds. They measure durations; order always comes from seq.

CREATE TABLE agents (
  name       TEXT PRIMARY KEY CHECK (name NOT IN ('broker','user')),
  project    TEXT NOT NULL
);

-- A session is one run of a host program. It lives exactly as long as the process that started it.
CREATE TABLE sessions (
  id           TEXT PRIMARY KEY,
  agent        TEXT NOT NULL REFERENCES agents(name),
  host         TEXT NOT NULL,
  host_ref     TEXT,                     -- the host's own conversation id, used to resume it
  pid          INTEGER NOT NULL,         -- `em run`; every process below it speaks as this agent
  pid_start    INTEGER NOT NULL,         -- microseconds; a reused pid does not inherit the name
  state        TEXT NOT NULL CHECK (state IN ('starting','working','idle','blocked','gone')),
  tasks_from   TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(tasks_from)), -- set by the person at launch
  continuations INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX one_live_session ON sessions(agent) WHERE state <> 'gone';
CREATE INDEX sessions_process ON sessions(pid, pid_start);   -- who calls, also after the session ended

CREATE TABLE messages (
  seq          INTEGER PRIMARY KEY,
  id           TEXT NOT NULL UNIQUE,
  thread       TEXT NOT NULL,
  sender       TEXT NOT NULL,            -- an agent, or 'broker'
  kind         TEXT NOT NULL,
  reply_to     TEXT REFERENCES messages(id),
  body         TEXT NOT NULL CHECK (json_valid(body)), -- the whole message as sent to receivers
  content      TEXT NOT NULL,            -- hash of what the sender chose, to tell a repeat from a conflict
  received_at  INTEGER NOT NULL,
  twin         TEXT NOT NULL DEFAULT ''  -- the same without the limits: a request with other limits is the same request (P4)
);
CREATE INDEX messages_twin ON messages(twin) WHERE twin <> '';
CREATE INDEX messages_reply ON messages(reply_to);
CREATE INDEX messages_content ON messages(content);              -- was exactly this sent before?
CREATE INDEX messages_recent ON messages(sender, received_at);   -- the rate limit

CREATE TABLE deliveries (
  message_seq  INTEGER NOT NULL REFERENCES messages(seq),
  recipient    TEXT NOT NULL REFERENCES agents(name),
  state        TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued','claimed','injected','expired','failed')),
  claimed_by   TEXT REFERENCES sessions(id),
  claim_gen    INTEGER NOT NULL DEFAULT 0 CHECK (claim_gen >= 0), -- raised at each claim and never lowered; a confirm with an older one does nothing
  attempts     INTEGER NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 5), -- claims since the message was sent or retried; not the attempt of the request (A1)
  lease_until  INTEGER,
  not_before   INTEGER,          -- released unshown (D2): nobody is handed it before
  deliver_at   INTEGER,                    -- the delivery limit, until it is met or has acted
  visible      INTEGER NOT NULL DEFAULT 0, -- a delivery was confirmed once: the receiver sees the text from then on (D4)
  only_for     TEXT REFERENCES sessions(id), -- a question that nobody else can answer; withdrawn when that session or its conversation ends (P2)
  check_of     INTEGER REFERENCES messages(seq), -- asks whether this interrupted task was done; only for a session that takes tasks from its sender
  confirmed_by TEXT REFERENCES sessions(id), -- since the last asking, and in the same conversation (P2)
  PRIMARY KEY (message_seq, recipient)
);
CREATE INDEX deliveries_check ON deliveries(check_of) WHERE check_of IS NOT NULL;
CREATE INDEX deliveries_limit ON deliveries(deliver_at) WHERE deliver_at IS NOT NULL;
-- Every handing over since the last asking.
CREATE TABLE claims (
  message_seq  INTEGER NOT NULL,
  recipient    TEXT NOT NULL,
  gen          INTEGER NOT NULL CHECK (gen > 0),
  session      TEXT NOT NULL REFERENCES sessions(id),
  released     INTEGER NOT NULL DEFAULT 0 CHECK (released IN (0,1)), -- never shown (D2)
  old          INTEGER NOT NULL DEFAULT 0 CHECK (old IN (0,1)), -- the conversation of the session changed afterwards
  FOREIGN KEY (message_seq, recipient) REFERENCES deliveries(message_seq, recipient),
  PRIMARY KEY (message_seq, recipient, gen)
);
CREATE INDEX claims_session ON claims(session);
CREATE INDEX deliveries_waiting ON deliveries(recipient, message_seq) WHERE state IN ('queued','claimed');

CREATE TABLE obligations (
  message_seq  INTEGER PRIMARY KEY REFERENCES messages(seq),
  debtor       TEXT NOT NULL REFERENCES agents(name),
  state        TEXT NOT NULL CHECK (state IN ('open','accepted','uncertain','escalated','answered','failed','declined','expired','cancelled')),
  reminders    INTEGER NOT NULL DEFAULT 0 CHECK (reminders BETWEEN 0 AND 2),
  progress     INTEGER NOT NULL DEFAULT 0 CHECK (progress BETWEEN 0 AND 5),
  waits_for    INTEGER REFERENCES messages(seq), -- the debtor's own question back in the present attempt (A4); no reminders until it closes
  handed_to    TEXT REFERENCES sessions(id),     -- the session that last saw the request
  closed_by    INTEGER REFERENCES messages(seq),
  asked_at     INTEGER NOT NULL,                 -- the sending, or the last time the person gave it back; limits count from here
  start_at     INTEGER,                          -- the start limit, until it is met or has acted
  outcome_at   INTEGER,                          -- the outcome limit, until it has acted
  accepted_ever INTEGER NOT NULL DEFAULT 0 CHECK (accepted_ever IN (0,1)),
  interrupted  INTEGER NOT NULL DEFAULT 0 CHECK (interrupted IN (0,1)),       -- a task whose present attempt was interrupted (I1)
  checked      TEXT CHECK (checked IN ('asked','not_done','unclear')), -- what the receiver said last about the present attempt (C4)
  given_first  INTEGER,                          -- when it was handed over first, in any attempt, and last (C2)
  given_last   INTEGER,
  taken        INTEGER NOT NULL DEFAULT 0,       -- accepted or reported on in the present attempt: too late to decline (S3)
  time_unknown INTEGER NOT NULL DEFAULT 0,       -- the computer restarted since the sending (T4)
  attempt      INTEGER NOT NULL DEFAULT 1 CHECK (attempt > 0),       -- raised each time the person gives it back (A1)
  cause        TEXT,                             -- of the last change: a limit or time_unknown
  late         TEXT                              -- how the outcome is marked: late, unknown or not at all
);
CREATE INDEX obligations_start ON obligations(start_at) WHERE start_at IS NOT NULL;
CREATE INDEX obligations_outcome ON obligations(outcome_at) WHERE outcome_at IS NOT NULL;
-- What the receiver found after an interruption, for the person and itself. The same one again is the same (C4).
CREATE TABLE findings (
  n            INTEGER PRIMARY KEY,
  message_seq  INTEGER NOT NULL REFERENCES obligations(message_seq),
  attempt      INTEGER NOT NULL CHECK (attempt > 0),
  key          TEXT NOT NULL,
  no           INTEGER NOT NULL,
  found        TEXT NOT NULL CHECK (found IN ('not_done','unclear')),
  note         TEXT NOT NULL,
  at           INTEGER NOT NULL,
  UNIQUE (message_seq, attempt, key)
);
-- Every accept that was taken, also one that changed nothing. Only the first of an attempt holds its permission (S2).
CREATE TABLE grants (
  id           TEXT PRIMARY KEY,
  sender       TEXT NOT NULL,
  content      TEXT NOT NULL,
  message_seq  INTEGER NOT NULL REFERENCES obligations(message_seq),
  attempt      INTEGER NOT NULL CHECK (attempt > 0),
  holds        INTEGER NOT NULL
);
-- Ids whose message was answered as a repeat of an earlier one. A lost answer must not make new work of them (P4).
CREATE TABLE names (
  id           TEXT PRIMARY KEY,
  sender       TEXT NOT NULL,
  content      TEXT NOT NULL,
  first        TEXT NOT NULL REFERENCES messages(id)
);
CREATE INDEX obligations_live ON obligations(debtor) WHERE state IN ('open','accepted','uncertain','escalated');

-- What happened to every obligation. Append-only, so a wrong closure can be traced.
CREATE TABLE obligation_events (
  n            INTEGER PRIMARY KEY,
  message_seq  INTEGER NOT NULL REFERENCES obligations(message_seq),
  event        TEXT NOT NULL,            -- opened, handed, reminded, restored, retried, or the new state
  cause        TEXT NOT NULL,            -- a message id, a session id, 'broker' or 'operator'
  why          TEXT,                     -- a limit or time_unknown
  at           INTEGER NOT NULL
);
CREATE INDEX events_of ON obligation_events(message_seq);

CREATE TRIGGER messages_fixed   BEFORE UPDATE ON messages BEGIN SELECT RAISE(ABORT, 'messages are never changed'); END;
CREATE TRIGGER messages_kept    BEFORE DELETE ON messages BEGIN SELECT RAISE(ABORT, 'messages are never deleted'); END;
CREATE TRIGGER events_fixed     BEFORE UPDATE ON obligation_events BEGIN SELECT RAISE(ABORT, 'history is append-only'); END;
CREATE TRIGGER events_kept      BEFORE DELETE ON obligation_events BEGIN SELECT RAISE(ABORT, 'history is append-only'); END;
-- A closed obligation stays closed.
CREATE TRIGGER closed_is_closed BEFORE UPDATE OF state ON obligations
  WHEN OLD.state IN ('answered','failed','declined','expired','cancelled')
  BEGIN SELECT RAISE(ABORT, 'the obligation is closed'); END;

CREATE TRIGGER IF NOT EXISTS closed_is_kept BEFORE DELETE ON obligations
  WHEN OLD.state IN ('answered','failed','declined','expired','cancelled')
  BEGIN SELECT RAISE(ABORT, 'the obligation is closed'); END;

-- The store of em/0.3. Neither this program nor one of em/0.2 opens the store of the other.
PRAGMA user_version = 3;
