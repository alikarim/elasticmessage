-- Existing version 3 stores. Add guards without copying history or changing version.
CREATE TRIGGER IF NOT EXISTS closed_is_kept BEFORE DELETE ON obligations
  WHEN OLD.state IN ('answered','failed','declined','expired','cancelled')
  BEGIN SELECT RAISE(ABORT, 'the obligation is closed'); END;

CREATE TRIGGER IF NOT EXISTS guard_claims_insert BEFORE INSERT ON claims
  WHEN NEW.gen <= 0 OR NEW.released NOT IN (0,1) OR NEW.old NOT IN (0,1) OR NOT EXISTS (SELECT 1 FROM deliveries WHERE message_seq=NEW.message_seq AND recipient=NEW.recipient)
  BEGIN SELECT RAISE(ABORT, 'invalid claims'); END;
CREATE TRIGGER IF NOT EXISTS guard_claims_update BEFORE UPDATE ON claims
  WHEN NEW.gen <= 0 OR NEW.released NOT IN (0,1) OR NEW.old NOT IN (0,1) OR NOT EXISTS (SELECT 1 FROM deliveries WHERE message_seq=NEW.message_seq AND recipient=NEW.recipient)
  BEGIN SELECT RAISE(ABORT, 'invalid claims'); END;
CREATE TRIGGER IF NOT EXISTS guard_deliveries_insert BEFORE INSERT ON deliveries
  WHEN NEW.claim_gen < 0 OR NEW.attempts NOT BETWEEN 0 AND 5
  BEGIN SELECT RAISE(ABORT, 'invalid deliveries'); END;
CREATE TRIGGER IF NOT EXISTS guard_deliveries_update BEFORE UPDATE ON deliveries
  WHEN NEW.claim_gen < 0 OR NEW.attempts NOT BETWEEN 0 AND 5
  BEGIN SELECT RAISE(ABORT, 'invalid deliveries'); END;
CREATE TRIGGER IF NOT EXISTS guard_obligations_insert BEFORE INSERT ON obligations
  WHEN NEW.attempt <= 0 OR NEW.accepted_ever NOT IN (0,1) OR NEW.interrupted NOT IN (0,1)
  BEGIN SELECT RAISE(ABORT, 'invalid obligations'); END;
CREATE TRIGGER IF NOT EXISTS guard_obligations_update BEFORE UPDATE ON obligations
  WHEN NEW.attempt <= 0 OR NEW.accepted_ever NOT IN (0,1) OR NEW.interrupted NOT IN (0,1)
  BEGIN SELECT RAISE(ABORT, 'invalid obligations'); END;
CREATE TRIGGER IF NOT EXISTS guard_findings_insert BEFORE INSERT ON findings
  WHEN NEW.attempt <= 0
  BEGIN SELECT RAISE(ABORT, 'invalid findings'); END;
CREATE TRIGGER IF NOT EXISTS guard_findings_update BEFORE UPDATE ON findings
  WHEN NEW.attempt <= 0
  BEGIN SELECT RAISE(ABORT, 'invalid findings'); END;
CREATE TRIGGER IF NOT EXISTS guard_grants_insert BEFORE INSERT ON grants
  WHEN NEW.attempt <= 0
  BEGIN SELECT RAISE(ABORT, 'invalid grants'); END;
CREATE TRIGGER IF NOT EXISTS guard_grants_update BEFORE UPDATE ON grants
  WHEN NEW.attempt <= 0
  BEGIN SELECT RAISE(ABORT, 'invalid grants'); END;
CREATE TRIGGER IF NOT EXISTS guard_claim_parent BEFORE DELETE ON deliveries
  WHEN EXISTS (SELECT 1 FROM claims WHERE message_seq=OLD.message_seq AND recipient=OLD.recipient)
  BEGIN SELECT RAISE(ABORT, 'delivery has claims'); END;
CREATE TRIGGER IF NOT EXISTS guard_claim_key BEFORE UPDATE OF message_seq,recipient ON deliveries
  WHEN EXISTS (SELECT 1 FROM claims WHERE message_seq=OLD.message_seq AND recipient=OLD.recipient)
  BEGIN SELECT RAISE(ABORT, 'delivery has claims'); END;
