-- Only catalog-owned slots use v3. The broker's em.db is unchanged.
CREATE TABLE outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL CHECK(kind IN ('expired','evicted','retry','close','recovered')),
    at_ms INTEGER NOT NULL,
    source INTEGER NOT NULL,
    UNIQUE(kind,source)
) STRICT;
CREATE TRIGGER lease_event AFTER UPDATE OF state ON leases
WHEN OLD.state IN ('online','disconnected') AND NEW.state IN ('expired','unknown','evicted')
BEGIN
    INSERT INTO outbox(kind,at_ms,source) VALUES
      (CASE NEW.state WHEN 'evicted' THEN 'evicted' ELSE 'expired' END,
       (SELECT broker_ms FROM anchor), NEW.lease_id);
END;
CREATE TRIGGER decision_event AFTER INSERT ON decision_audit
BEGIN
    INSERT INTO outbox(kind,at_ms,source)
       SELECT CASE method WHEN 'request.close' THEN 'close' ELSE 'retry' END,
              NEW.recorded_ms,NEW.op FROM operations WHERE seq=NEW.op;
END;
CREATE TRIGGER recovery_event AFTER UPDATE OF recovered ON operations
WHEN NEW.recovered=1 AND OLD.recovered=0
BEGIN
    INSERT INTO outbox(kind,at_ms,source) VALUES ('recovered',(SELECT broker_ms FROM anchor),NEW.seq);
END;
CREATE TRIGGER outbox_limit BEFORE INSERT ON outbox
WHEN (SELECT COUNT(*) FROM outbox)>=8192
BEGIN SELECT RAISE(ABORT,'audit backlog'); END;
PRAGMA user_version=3;
