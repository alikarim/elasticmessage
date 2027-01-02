//! Narrow, read-only facts unavailable through the broker's paged APIs.
//! The worker owns both connections. All writes to em.db go through Broker.
use super::{Fence, Result};
use crate::Failure;
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::path::Path;

pub(super) struct Facts(pub(super) Connection);

impl Facts {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? != 3 {
            return Err(Failure::Unavailable);
        }
        Ok(Self(db))
    }

    pub fn integrity(&self) -> Result<()> {
        super::lifecycle::integrity(&self.0)
    }
    pub fn empty(&self) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM agents) AND NOT EXISTS(SELECT 1 FROM client_participants)
            AND NOT EXISTS(SELECT 1 FROM messages)", [], |r| r.get(0),
        )?)
    }

    pub fn routed(&self, name: &str, room: &str) -> Result<bool> {
        Ok(self
            .0
            .prepare("SELECT 1 FROM client_projects WHERE name=? AND project=?")?
            .exists([name, room])?)
    }

    pub fn counts(&self) -> Result<(i64, i64, i64)> {
        Ok(self.0.query_row(
            "SELECT (SELECT COUNT(*) FROM sessions), (SELECT COUNT(*) FROM client_participants),
                (SELECT COUNT(*) FROM client_projects)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    }

    pub fn session(&self, f: &Fence, name: &str, host: &str, live: bool) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=? AND agent=? AND host=?
            AND pid=? AND pid_start=? AND (state<>'gone')=?)",
            params![f.session_id, name, host, f.lease_id, f.lease_epoch, live],
            |r| r.get(0),
        )?)
    }

    pub fn accepts(&self, name: &str, sender: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions s,json_each(s.tasks_from) t
            WHERE s.agent=? AND s.state<>'gone' AND t.value=?)",
            [name, sender],
            |r| r.get(0),
        )?)
    }

    pub fn busy(&self, name: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM deliveries WHERE recipient=?1 AND state IN ('queued','claimed'))
            OR EXISTS(SELECT 1 FROM obligations o JOIN messages m ON m.seq=o.message_seq
            WHERE (o.debtor=?1 OR m.sender=?1) AND o.state IN ('open','accepted','uncertain','escalated'))",
            [name], |r| r.get(0),
        )?)
    }

    pub fn debtor(&self, id: &str, name: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m JOIN obligations o ON o.message_seq=m.seq
            WHERE m.id=? AND o.debtor=?)",
            [id, name],
            |r| r.get(0),
        )?)
    }

    // Claims only cover the current attempt. A retry clears them. Never
    // attribute an old host's report to a different attempt.
    pub fn claimed(&self, id: &str, name: &str, sid: &str, attempt: i64) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m JOIN obligations o ON o.message_seq=m.seq
            JOIN claims c ON c.message_seq=o.message_seq AND c.recipient=o.debtor
            WHERE m.id=? AND o.debtor=? AND c.session=? AND c.released=0 AND o.attempt=?)",
            params![id, name, sid, attempt],
            |r| r.get(0),
        )?)
    }

    // Limit both the scan and result, even when a participant has no requests.
    pub fn outstanding(&self, name: &str, after: i64, limit: usize) -> Result<Value> {
        if !(1..=50).contains(&limit) || !(0..=super::MAX_ID).contains(&after) {
            return Err(Failure::Denied);
        }
        let end = (after + 256).min(self.0.query_row(
            "SELECT COALESCE(MAX(seq),0) FROM messages",
            [],
            |r| r.get::<_, i64>(0),
        )?);
        let mut query = self.0.prepare(
            "SELECT m.seq,m.id,o.attempt,o.state FROM messages m
            JOIN obligations o ON m.seq=o.message_seq WHERE m.seq>?1 AND m.seq<=?2
            AND (m.sender=?3 OR o.debtor=?3) AND o.state IN ('open','accepted','uncertain','escalated')
            ORDER BY m.seq LIMIT ?4",
        )?;
        let mut rows = query.query(params![after, end, name, limit as i64])?;
        let mut output = Vec::new();
        let mut last = after;
        while let Some(r) = rows.next()? {
            last = r.get(0)?;
            output.push(json!({
                "id": r.get::<_, String>(1)?,
                "attempt": r.get::<_, i64>(2)?,
                "state": r.get::<_, String>(3)?
            }));
        }
        let cursor = if output.len() == limit { last } else { end };
        let more: bool = self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE seq>?)",
            [cursor],
            |r| r.get(0),
        )?;
        Ok(json!({"requests":output,"next":more.then_some(cursor)}))
    }
}
