use super::{witness::Intent, *};
use crate::store::Tracker;

impl Registry {
    pub(super) fn tracker(&self) -> Option<&Tracker> {
        self.adapter.journal()?.tracker.as_ref()
    }
    pub(crate) fn reserve_message(&self, d: &mut em_broker::Draft, sender: &str) -> Result<()> {
        let Some(t) = self.tracker() else {
            return Ok(());
        };
        if let Some(id) = &d.id {
            let old=self.facts.0.prepare("SELECT 1 FROM messages WHERE id=?1 UNION ALL SELECT 1 FROM names WHERE id=?1 UNION ALL SELECT 1 FROM grants WHERE id=?1")?.exists([id])?;
            if old {
                return t.access(|db|{
                    if db.prepare("SELECT 1 FROM restores WHERE inc=?1 AND NOT EXISTS(SELECT 1 FROM work WHERE room=?2 AND message=?3 AND inc=?1)")?.exists(params![t.inc,t.id,id])?{
                        return Err(Failure::Conflict);
                    }
                    Ok(())
                });
            }
        }
        t.message(d, sender)
    }
    pub(super) fn through(&self, id: &str, attempt: i64) -> Result<i64> {
        let Some(t) = self.tracker() else {
            return Ok(attempt);
        };
        t.access(|db| {
            Ok(db
                .query_row(
                    "SELECT attempt FROM work WHERE room=? AND message=?",
                    params![t.id, id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
                .unwrap_or_default()
                .max(attempt))
        })
    }
    // Reserve before the journal prepare can commit. An unused reservation
    // after a crash remains charged and may need manual reconciliation.
    pub(super) fn reserve_change(
        &self,
        op: &str,
        account: &[u8],
        change: Option<&Intent>,
    ) -> Result<()> {
        let Some(t) = self.tracker() else {
            return Ok(());
        };
        if matches!(change, Some(Intent::Expire { .. })) {
            return Ok(());
        }
        t.access(|db| {
            if !db
                .prepare("SELECT 1 FROM floors WHERE room=?")?
                .exists([&t.id])?
            {
                return Ok(());
            }
            let tx = db.transaction()?;
            if tx.execute(
                "INSERT OR IGNORE INTO charges VALUES(?,?,?,?)",
                params![t.id, op, account, t.inc],
            )? != 1
                && !(matches!(change, Some(Intent::Stop { .. }))
                    && tx
                        .prepare(
                            "SELECT 1 FROM charges WHERE room=? AND op=? AND account=? AND inc=?",
                        )?
                        .exists(params![t.id, op, account, t.inc])?)
            {
                return Err(Failure::Conflict);
            }
            match change {
                Some(Intent::Open { lease, epoch, .. }) => {
                    tx.execute(
                        "UPDATE floors SET lease=MAX(lease,?),epoch=MAX(epoch,?) WHERE room=?",
                        params![lease, epoch, t.id],
                    )?;
                }
                Some(Intent::Register {
                    name, mode, owner, ..
                }) if tx.execute(
                    "INSERT OR IGNORE INTO reservations VALUES(?,?,?,?,0)",
                    params![t.id, name, owner, mode],
                )? != 1 =>
                {
                    return Err(Failure::Denied);
                }
                Some(Intent::Retire { name, .. })
                    if tx.execute(
                        "UPDATE reservations SET retired=1 WHERE room=? AND name=?",
                        params![t.id, name],
                    )? != 1 =>
                {
                    return Err(Failure::Unavailable);
                }
                Some(Intent::Decide(d)) if d.retry => {
                    tx.execute(
                        "UPDATE work SET attempt=MAX(attempt,?) WHERE room=? AND message=?",
                        params![d.attempt + 1, t.id, d.id],
                    )?;
                }
                _ => {}
            }
            tx.execute(
                "UPDATE floors SET clock=MAX(clock,?) WHERE room=?",
                params![self.now_ms, t.id],
            )?;
            tx.commit()?;
            Ok(())
        })
    }
    pub(crate) fn backup_sources(&self, b: &Broker) -> Result<(&Connection, &Connection)> {
        self.directory()?.validate()?;
        self.check_bindings(b)?;
        if !self.meta.is_autocommit() || self.meta.prepare("SELECT 1 FROM activation WHERE phase<>'active' OR recovery_cut_ms IS NOT NULL UNION ALL SELECT 1 FROM outbox")?.exists([])? {
            return Err(Failure::Conflict);
        }
        Ok((&self.meta, &self.facts.0))
    }
}
