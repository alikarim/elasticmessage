use super::*;
use em_clock::Since;
use std::{path::Path, time::Duration};

pub(crate) struct Setup<'a> {
    pub path: &'a Path,
    pub adapter: CrossStore,
}

pub(crate) enum CrossStore {
    Journal(Box<Directory>),
    #[cfg(test)]
    Disposable,
}

impl CrossStore {
    pub(crate) fn journal(&self) -> Option<&Directory> {
        match self {
            Self::Journal(d) => Some(d),
            #[cfg(test)]
            Self::Disposable => None,
        }
    }
}
pub(super) fn integrity(db: &Connection) -> Result<()> {
    if db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))? != "ok"
        || db.prepare("PRAGMA foreign_key_check")?.exists([])?
    {
        return Err(Failure::Unavailable);
    }
    Ok(())
}

pub(crate) enum Change<'a> {
    Register {
        name: String,
        mode: String,
        owner: &'a str,
    },
    Retire {
        name: String,
    },
    Open {
        open: Open,
        id: String,
        identity: LivenessIdentity,
    },
    End {
        f: &'a Fence,
        evict: bool,
    },
    Expire {
        unknown: bool,
    },
}

fn millis(d: Duration) -> Result<i64> {
    i64::try_from(d.as_millis()).map_err(|_| Failure::Unavailable)
}

impl Registry {
    pub fn load(room: &str, b: &Broker, setup: Setup<'_>) -> Result<Self> {
        let facts = Facts::open(&setup.path.join("em.db"))?;
        let mut meta = Connection::open_with_flags(
            setup.path.join("meta.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                | match &setup.adapter {
                    CrossStore::Journal(_) => rusqlite::OpenFlags::empty(),
                    #[cfg(test)]
                    CrossStore::Disposable => rusqlite::OpenFlags::SQLITE_OPEN_CREATE,
                },
        )?;
        meta.busy_timeout(Duration::ZERO)?;
        let version: i64 = meta.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if !match &setup.adapter {
            CrossStore::Journal(d) => {
                version
                    == if d.creating {
                        0
                    } else if d.managed {
                        3
                    } else {
                        2
                    }
            }
            #[cfg(test)]
            CrossStore::Disposable => matches!(version, 0 | 1),
        } {
            return Err(Failure::Unavailable);
        }
        meta.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;",
        )?;
        let elapsed = millis(em_clock::elapsed())?;
        let boot = em_clock::boot();
        if version == 0 {
            if !facts.empty()? {
                return Err(Failure::Unavailable);
            }
            let tx = meta.transaction()?;
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.execute(
                "INSERT INTO anchor VALUES(1,?,?,?,?)",
                params![room, boot, elapsed, millis(em_clock::wall())?],
            )?;
            if let Some(d) = setup.adapter.journal() {
                tx.execute_batch(include_str!("journal.sql"))?;
                if d.managed {
                    tx.execute_batch(include_str!("managed.sql"))?;
                }
                tx.execute(
                    "INSERT INTO activation VALUES(?,?,'creating',1,NULL,0)",
                    params![room, d.incarnation()],
                )?;
            }
            tx.commit()?;
        }
        let (was, then, broker): (String, i64, i64) = meta.query_row(
            "SELECT boot,elapsed_ms,broker_ms FROM anchor WHERE room_id=?",
            [room],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let (delta, unknown) = match em_clock::since(
            &was,
            Duration::from_millis(then as u64),
            &boot,
            Duration::from_millis(elapsed as u64),
        ) {
            Since::Same(d) => (d, false),
            Since::Unknown(d) | Since::Restarted(d) => (d, true),
        };
        let latest = b
            .latest()
            .map_err(|_| Failure::Unavailable)?
            .checked_mul(1000)
            .ok_or(Failure::Unavailable)?;
        let now_ms = broker
            .checked_add(millis(delta)?)
            .ok_or(Failure::Unavailable)?
            .max(latest);
        if now_ms > MAX_ID - EVICTION_MS {
            return Err(Failure::Unavailable);
        }
        let mut s = Self {
            meta,
            facts,
            room: room.to_owned(),
            adapter: setup.adapter,
            now_ms,
            elapsed_ms: elapsed,
            revision: 0,
            failed: false,
            gate: Default::default(),
            audit_events: Default::default(),
        };
        let reload = s.adapter.journal().and_then(|d| d.ticket.as_ref());
        if let Some(t) = reload
            && (unknown || t.anchor != broker || t.boot != boot || s.pinned()?)
        {
            return Err(Failure::Unavailable);
        }
        let cold = reload.is_some();
        let mut unknown = unknown;
        let mut cut = now_ms;
        if s.durable() {
            integrity(&s.meta)?;
            s.begin()?;
            let (last, sticky): (Option<i64>, bool) = s.meta.query_row(
                "SELECT recovery_cut_ms,unknown_downtime FROM activation WHERE room_id=?",
                [room],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            unknown |= sticky;
            cut = last.unwrap_or(now_ms);
            if !(0..=MAX_ID - EVICTION_MS).contains(&cut) {
                return Err(Failure::Unavailable);
            }
            // A second boot can supply a weaker elapsed-time lower bound.
            // Keep the first cut both as a floor and as the sole grace anchor.
            s.now_ms = s.now_ms.max(cut);
            s.meta.execute(
                "UPDATE activation SET phase='recovering',recovery_cut_ms=?,unknown_downtime=?",
                params![cut, unknown],
            )?;
            s.boundary()?;
            s.recover(b)?;
        }
        let now_ms = s.now_ms;
        s.check_bindings(b)?;
        if unknown {
            s.apply(b, &Key::system(), Change::Expire { unknown: true })?;
        } else {
            // Expire first, including equality. Grace does not renew presence.
            s.expire(b)?;
            if !cold {
                s.meta.execute(
                    &format!(
                        "UPDATE leases SET expires_at_broker_ms=MAX(expires_at_broker_ms,?1)
                WHERE {LIVE} AND expires_at_broker_ms>?2"
                    ),
                    params![cut + PRESENCE_MS, now_ms],
                )?;
            }
        }
        // Commit the restart cut before resampling. Re-entry reuses its
        // original deadline for grace even if this process dies again.
        s.tick(b)?;
        s.meta.execute(
            "UPDATE anchor SET boot=?,elapsed_ms=?,broker_ms=? WHERE singleton=1",
            params![boot, elapsed, now_ms],
        )?;
        if s.durable() {
            s.boundary()?;
            s.advance(b, true)?;
            s.check_bindings(b)?;
            s.meta.execute(
                "UPDATE activation SET phase='active',recovery_cut_ms=NULL,unknown_downtime=0",
                [],
            )?;
            s.finish(true)?;
            match &mut s.adapter {
                CrossStore::Journal(d) => d.publish()?,
                #[cfg(test)]
                CrossStore::Disposable => {}
            }
        }
        Ok(s)
    }

    pub fn fail(&mut self) {
        self.failed = true
    }
    pub fn durable(&self) -> bool {
        matches!(self.adapter, CrossStore::Journal(_))
    }
    pub fn directory(&self) -> Result<&Directory> {
        match &self.adapter {
            CrossStore::Journal(d) => Ok(d),
            #[cfg(test)]
            CrossStore::Disposable => Err(Failure::Unavailable),
        }
    }
    fn begin(&self) -> Result<()> {
        if !self.durable() {
            return Ok(());
        }
        let d = self.directory()?;
        d.validate()?;
        self.meta.execute_batch("BEGIN IMMEDIATE")?;
        if !d.creating {
            d.check_activation(&self.meta)?;
        }
        Ok(())
    }
    pub(super) fn boundary(&self) -> Result<()> {
        if self.durable() {
            self.meta.execute_batch("COMMIT")?;
            self.begin()?;
        }
        Ok(())
    }
    pub fn prepare(&mut self, b: &Broker, tick: bool) -> Result<()> {
        if self.failed {
            return Err(Failure::Unavailable);
        }
        self.begin()?;
        if self.durable()
            && (self
                .meta
                .prepare("SELECT 1 FROM activation WHERE phase<>'active'")?
                .exists([])?
                || self
                    .meta
                    .prepare("SELECT 1 FROM operations WHERE state NOT IN ('Confirmed','Aborted')")?
                    .exists([])?)
        {
            return Err(Failure::Unavailable);
        }
        self.advance(b, tick)?;
        if tick {
            self.finish(true)
        } else {
            self.boundary()
        }
    }
    pub fn finish(&mut self, success: bool) -> Result<()> {
        if self.durable() && !self.meta.is_autocommit() {
            self.meta
                .execute_batch(if success { "COMMIT" } else { "ROLLBACK" })?;
        }
        Ok(())
    }

    pub(super) fn check_bindings(&self, b: &Broker) -> Result<()> {
        // Burned reservations can exceed the last installed lease, but a
        // smaller high-water mark would allow a previously used fence.
        if self.durable() && (self.meta.prepare(
            "SELECT 1 FROM activation WHERE next_lease <= (SELECT COALESCE(MAX(lease_id),0) FROM leases)
             UNION ALL SELECT 1 FROM participants p LEFT JOIN epoch_floor e USING(participant_id)
             WHERE e.last_reserved IS NULL OR e.last_reserved < (SELECT COALESCE(MAX(lease_epoch),0)
                     FROM leases l WHERE l.participant_id=p.participant_id)
             UNION ALL SELECT 1 FROM operations WHERE state NOT IN ('Confirmed','Aborted')
             UNION ALL SELECT 1 FROM expiry_targets"
        )?.exists([])? || self.facts.0.prepare(
            "SELECT 1 FROM agents a WHERE project<>? OR NOT EXISTS(SELECT 1 FROM sessions s WHERE s.agent=a.name)"
        )?.exists([&self.room])?) {
            return Err(Failure::Unavailable);
        }
        // Check both directions before tick can interpret a missing binding
        // as process death. Terminal sessions still identify evidence.
        let mut stmt = self.meta.prepare(&format!(
            "SELECT l.session_id,l.lease_id,l.lease_epoch,p.name,l.host_id,{LIVE},
                    p.status='active' AND l.generation=p.generation
             FROM leases l JOIN participants p USING(participant_id)
             WHERE p.mode='agent' AND room_id=?"
        ))?;
        let mut rows = stmt.query([&self.room])?;
        let mut sessions = 0;
        while let Some(r) = rows.next()? {
            let f = Fence {
                session_id: r.get(0)?,
                lease_id: r.get(1)?,
                lease_epoch: r.get(2)?,
            };
            let live = r.get(5)?;
            if (live && !r.get::<_, bool>(6)?)
                || !self.facts.session(
                    &f,
                    &r.get::<_, String>(3)?,
                    &r.get::<_, String>(4)?,
                    live,
                )?
            {
                return Err(Failure::Unavailable);
            }
            sessions += 1;
        }
        let mut history = 0;
        let mut routes = 0;
        let mut stmt = self.meta.prepare(
            "SELECT name,status='active' FROM participants WHERE mode='history' AND room_id=?",
        )?;
        let mut rows = stmt.query([&self.room])?;
        while let Some(r) = rows.next()? {
            let name: String = r.get(0)?;
            if !b.is_history(&name).map_err(|_| Failure::Unavailable)? {
                return Err(Failure::Unavailable);
            }
            history += 1;
            if r.get::<_, bool>(1)? {
                if !self.facts.routed(&name, &self.room)? {
                    return Err(Failure::Unavailable);
                }
                routes += 1;
            }
        }
        if self.facts.counts()? != (sessions, history, routes)
            || sessions
                != self
                    .meta
                    .query_row("SELECT COUNT(*) FROM leases", [], |r| r.get::<_, i64>(0))?
        {
            return Err(Failure::Unavailable);
        }
        Ok(())
    }

    pub(super) fn apply(&mut self, b: &Broker, key: &Key, change: Change<'_>) -> Result<Value> {
        if self.failed {
            return Err(Failure::Unavailable);
        }
        let result = match self.adapter {
            CrossStore::Journal(_) => self.journal_change(b, key, change),
            #[cfg(test)]
            CrossStore::Disposable => {
                disposable(&mut self.meta, b, &self.room, self.now_ms, change)
            }
        };
        if result.is_ok() {
            self.revision += 1
        }
        if matches!(result, Err(Failure::Unavailable)) {
            self.failed = true;
        }
        result
    }

    fn expire(&mut self, b: &Broker) -> Result<()> {
        if self
            .meta
            .prepare(&format!(
                "SELECT 1 FROM leases WHERE {LIVE} AND expires_at_broker_ms<=?"
            ))?
            .exists([self.now_ms])?
        {
            self.apply(b, &Key::system(), Change::Expire { unknown: false })?;
        }
        if self.meta.execute(
            "UPDATE leases SET state='disconnected' WHERE state='online' AND heartbeat_ms<=?",
            [self.now_ms - PRESENCE_MS],
        )? != 0
        {
            self.revision += 1
        }
        Ok(())
    }

    pub fn advance(&mut self, b: &Broker, tick: bool) -> Result<()> {
        if self.failed {
            return Err(Failure::Unavailable);
        }
        let elapsed = millis(em_clock::elapsed())?;
        if elapsed < self.elapsed_ms {
            self.failed = true;
            return Err(Failure::Unavailable);
        }
        let next = self
            .now_ms
            .checked_add(elapsed - self.elapsed_ms)
            .filter(|t| *t <= MAX_ID - EVICTION_MS)
            .ok_or(Failure::Unavailable)?;
        if next != self.now_ms {
            // Keep the time floor even on a later reboot with unknown downtime.
            if self.meta.execute(
                "UPDATE anchor SET elapsed_ms=?,broker_ms=? WHERE singleton=1",
                params![elapsed, next],
            )? != 1
            {
                return Err(Failure::Unavailable);
            }
            if let Some(t) = self.tracker() {
                t.access(|db| {
                    db.execute(
                        "UPDATE floors SET clock=?1 WHERE room=?2 AND clock<?1",
                        params![next, t.id],
                    )?;
                    Ok(())
                })?;
            }
            self.now_ms = next;
            self.elapsed_ms = elapsed;
        }
        self.expire(b)?;
        if tick {
            self.tick(b)?
        }
        Ok(())
    }

    fn tick(&self, b: &Broker) -> Result<()> {
        let mut pairs = self.meta.prepare(&format!(
            "SELECT lease_id,lease_epoch FROM leases WHERE {LIVE} AND expires_at_broker_ms>?"
        ))?;
        let live = pairs
            .query_map([self.now_ms], |r| {
                Ok(LivenessIdentity::RemoteLease {
                    lease_id: r.get(0)?,
                    epoch: r.get(1)?,
                }
                .pair())
            })?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        b.tick(self.now_ms / 1000, |id, epoch| live.contains(&(id, epoch)))
            .map_err(|_| Failure::Unavailable)
    }
}

#[cfg(test)]
fn disposable(
    db: &mut Connection,
    b: &Broker,
    room: &str,
    now: i64,
    change: Change<'_>,
) -> Result<Value> {
    // For a synthetic pair only. The transaction covers metadata alone.
    // A storage fault poisons this room. Discard both files on failure.
    let tx = db.transaction()?;
    let seconds = now / 1000;
    let unavailable = |_: em_protocol::Refusal| Failure::Unavailable;
    let mut result = Value::Null;
    match change {
        Change::Register { name, mode, owner } => {
            let id = em_protocol::new_id("par_");
            tx.execute(
                "INSERT INTO participants(participant_id,room_id,name,owner_account_id,mode)
                     VALUES(?,?,?,?,?)",
                params![id, room, name, owner, mode],
            )?;
            if mode == "history" {
                b.register_client_route(&name, room).map_err(unavailable)?;
            }
            result = json!({"participant_id":id,"generation":1});
        }
        Change::Retire { name } => {
            tx.execute(
                "UPDATE participants SET status='retired',generation=generation+1
                     WHERE name=? AND status='active'",
                [&name],
            )?;
            tx.execute(
                "DELETE FROM allow_tasks_from
                     WHERE recipient IN (SELECT participant_id FROM participants WHERE name=?1)
                     OR sender IN (SELECT participant_id FROM participants WHERE name=?1)",
                [&name],
            )?;
            if b.is_history(&name).map_err(unavailable)? {
                b.remove_route(&name, room).map_err(unavailable)?;
            }
        }
        Change::Open { open, id, identity } => {
            let pair = identity.pair();
            let out = b
                .open_with_reach(&Caller::Operator, &open, pair, seconds, None)
                .map_err(unavailable)?;
            let f = Fence {
                session_id: out["session"].as_str().ok_or(Failure::Unavailable)?.into(),
                lease_id: pair.0,
                lease_epoch: pair.1,
            };
            tx.execute(
                "INSERT INTO leases(lease_id,session_id,participant_id,generation,host_id,
                                        lease_epoch,heartbeat_ms,expires_at_broker_ms,state)
                     VALUES(?1,?2,?3,(SELECT generation FROM participants WHERE participant_id=?3),
                            ?4,?5,?6,?7,'online')",
                params![
                    pair.0,
                    f.session_id,
                    id,
                    open.host,
                    pair.1,
                    now,
                    now + EVICTION_MS
                ],
            )?;
            result = json!(f);
            result["expires_at_broker_ms"] = json!(now + EVICTION_MS);
            result["owed"] = out["owed"].clone();
            result["undecided"] = out["undecided"].clone();
        }
        Change::End { f, evict } => {
            let reason = if evict { "evicted" } else { "ended" };
            let sql = format!(
                "UPDATE leases SET state=?
                     WHERE session_id=? AND lease_id=? AND lease_epoch=? AND {LIVE}"
            );
            if tx.execute(
                &sql,
                params![reason, f.session_id, f.lease_id, f.lease_epoch],
            )? != 1
            {
                return Err(Failure::StaleEpoch);
            }
            b.end_session(&f.session_id, seconds).map_err(unavailable)?;
        }
        Change::Expire { unknown } => {
            if unknown {
                tx.execute(
                    &format!("UPDATE leases SET state='unknown' WHERE {LIVE}"),
                    [],
                )?;
                b.restarted(seconds, |_, _| false).map_err(unavailable)?;
                b.tick(seconds, |_, _| false).map_err(unavailable)?;
            } else {
                let sql = format!(
                    "SELECT session_id FROM leases WHERE {LIVE}
                         AND expires_at_broker_ms<=? ORDER BY lease_id"
                );
                let ids = tx
                    .prepare(&sql)?
                    .query_map([now], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for id in ids {
                    tx.execute(
                        "UPDATE leases SET state='expired' WHERE session_id=?",
                        [&id],
                    )?;
                    b.end_session(&id, seconds).map_err(unavailable)?;
                }
            }
        }
    }
    tx.commit()?;
    Ok(result)
}
