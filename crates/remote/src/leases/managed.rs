use super::*;
pub(crate) type Events = Vec<(i64, String, i64)>;

impl Registry {
    pub fn healthy(&self) -> bool {
        self.adapter
            .journal()
            .and_then(|d| d.health.as_ref())
            .is_none_or(|health| health.load(std::sync::atomic::Ordering::Acquire))
    }

    pub fn pinned(&self) -> Result<bool> {
        Ok(self
            .meta
            .prepare(&format!(
                "SELECT 1 FROM leases WHERE {LIVE}
        UNION ALL SELECT 1 FROM operations WHERE state NOT IN ('Confirmed','Aborted')
        UNION ALL SELECT 1 FROM expiry_targets UNION ALL SELECT 1 FROM outbox"
            ))?
            .exists([])?)
    }
    pub fn can_archive(&self) -> Result<bool> {
        Ok(!self.pinned()? && !self.facts.0.prepare(
            "SELECT 1 FROM obligations WHERE state IN ('open','accepted','uncertain','escalated')
             UNION ALL SELECT 1 FROM deliveries WHERE state IN ('queued','claimed')")?.exists([])?)
    }
    pub fn suspend(&mut self, b: &Broker) -> Result<()> {
        let leases = self
            .meta
            .prepare(&format!(
                "SELECT session_id,lease_id,lease_epoch FROM leases WHERE {LIVE}"
            ))?
            .query_map([], |r| {
                Ok(Fence {
                    session_id: r.get(0)?,
                    lease_id: r.get(1)?,
                    lease_epoch: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for f in leases {
            self.apply(
                b,
                &Key::stop(&f.session_id),
                lifecycle::Change::End { f: &f, evict: true },
            )?;
        }
        Ok(())
    }
    pub fn events(&self) -> Result<Events> {
        Ok(self
            .meta
            .prepare("SELECT seq,kind,at_ms FROM outbox ORDER BY seq LIMIT 128")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn ack_events(&self, seq: i64) -> Result<()> {
        self.meta
            .execute("DELETE FROM outbox WHERE seq<=?", [seq])?;
        Ok(())
    }
    pub fn gauges(&self) -> Result<(i64, i64, i64)> {
        Ok(self.meta.query_row(
            "SELECT (SELECT count(*) FROM leases WHERE state='online'),
            (SELECT count(*) FROM leases WHERE state='disconnected'),(SELECT count(*) FROM outbox)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    }
    pub fn backlogged(&self) -> Result<bool> {
        if !self.adapter.journal().is_some_and(|d| d.managed) {
            return Ok(false);
        }
        Ok(self
            .meta
            .prepare("SELECT 1 FROM outbox LIMIT 1 OFFSET 7679")?
            .exists([])?)
    }
}
