-- Elastic Message broker store, version 2 (SQLite). The broker reads this file; there is no second copy.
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
  expires_at   INTEGER
);
CREATE INDEX messages_reply ON messages(reply_to);
CREATE INDEX messages_content ON messages(content);              -- was exactly this sent before?
CREATE INDEX messages_recent ON messages(sender, received_at);   -- the rate limit

CREATE TABLE deliveries (
  message_seq  INTEGER NOT NULL REFERENCES messages(seq),
  recipient    TEXT NOT NULL REFERENCES agents(name),
  state        TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued','claimed','injected','expired','failed')),
  claimed_by   TEXT REFERENCES sessions(id),
  claim_gen    INTEGER NOT NULL DEFAULT 0, -- raised at each claim and never lowered; a confirm with an older one does nothing
  attempts     INTEGER NOT NULL DEFAULT 0, -- claims since the message was sent or retried
  lease_until  INTEGER,
  PRIMARY KEY (message_seq, recipient)
);
CREATE INDEX deliveries_waiting ON deliveries(recipient, message_seq) WHERE state IN ('queued','claimed');

CREATE TABLE obligations (
  message_seq  INTEGER PRIMARY KEY REFERENCES messages(seq),
  debtor       TEXT NOT NULL REFERENCES agents(name),
  state        TEXT NOT NULL CHECK (state IN ('open','accepted','uncertain','escalated','answered','failed','declined','expired','cancelled')),
  reminders    INTEGER NOT NULL DEFAULT 0 CHECK (reminders BETWEEN 0 AND 2),
  progress     INTEGER NOT NULL DEFAULT 0 CHECK (progress BETWEEN 0 AND 5),
  waits_for    INTEGER REFERENCES messages(seq), -- the debtor's own question back; no reminders until it closes
  handed_to    TEXT REFERENCES sessions(id),     -- the session that last saw the request
  closed_by    INTEGER REFERENCES messages(seq)
);
CREATE INDEX obligations_live ON obligations(debtor) WHERE state IN ('open','accepted','uncertain','escalated');

-- What happened to every obligation. Append-only, so a wrong closure can be traced.
CREATE TABLE obligation_events (
  n            INTEGER PRIMARY KEY,
  message_seq  INTEGER NOT NULL REFERENCES obligations(message_seq),
  event        TEXT NOT NULL,            -- opened, handed, reminded, restored, retried, or the new state
  cause        TEXT NOT NULL,            -- a message id, a session id, 'broker' or 'operator'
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

PRAGMA user_version = 2;
