//! Exact preimages and durable witnesses. Read only the target changed by
//! this operation. Broker ticks may have advanced other obligations.
use super::journal::{cut, digest, ensure};
use super::lifecycle::Change;
use super::operator::Decision;
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Intent {
    Register {
        id: String,
        name: String,
        owner: String,
        mode: String,
    },
    Retire {
        id: String,
        name: String,
        generation: i64,
        history: bool,
    },
    Open {
        id: String,
        generation: i64,
        name: String,
        host: String,
        grants: Vec<String>,
        lease: i64,
        epoch: i64,
    },
    Stop {
        f: Fence,
        evict: bool,
    },
    Expire {
        unknown: bool,
    },
    Set {
        f: Fence,
        reference: bool,
        before: Value,
        after: Value,
    },
    Checked {
        f: Fence,
        seq: i64,
        attempt: i64,
        previous: i64,
        key: String,
        content: Vec<u8>,
    },
    Decide(Decision),
}
impl Intent {
    pub fn method(&self) -> &'static str {
        match self {
            Self::Register { .. } => "participant.register",
            Self::Retire { .. } => "participant.retire",
            Self::Open { .. } => "session.open",
            Self::Stop { evict: true, .. } => "session.evict",
            Self::Stop { .. } => "session.end",
            Self::Expire { .. } => "system.expire",
            Self::Set {
                reference: true, ..
            } => "session.ref",
            Self::Set { .. } => "session.state",
            Self::Checked { .. } => "request.checked",
            Self::Decide(d) => {
                if d.retry {
                    "request.retry"
                } else {
                    "request.close"
                }
            }
        }
    }
    pub fn revocation(&self) -> bool {
        matches!(
            self,
            Self::Stop { .. } | Self::Expire { .. } | Self::Retire { .. }
        )
    }
    pub fn meta_only(&self) -> bool {
        matches!(self,Self::Register{mode,..} if mode=="agent")
            || matches!(self, Self::Retire { history: false, .. })
    }
    pub fn result_without_broker(&self) -> Value {
        match self {
            Self::Register { id, .. } => json!({"participant_id":id,"generation":1}),
            _ => Value::Null,
        }
    }
    pub fn apply(&self, b: &Broker, room: &str, now: i64) -> Answer {
        match self {
            Self::Register { name, .. } => b.register_client_route(name, room)?,
            Self::Retire { name, .. } => {
                b.remove_route(name, room)?;
            }
            Self::Open {
                name,
                host,
                grants,
                lease,
                epoch,
                ..
            } => {
                return b.open_with_reach(
                    &Caller::Operator,
                    &Open {
                        name: name.clone(),
                        project: room.into(),
                        host: host.clone(),
                        host_ref: None,
                        tasks_from: grants.clone(),
                    },
                    LivenessIdentity::RemoteLease {
                        lease_id: *lease,
                        epoch: *epoch,
                    }
                    .pair(),
                    now,
                    None,
                );
            }
            Self::Stop { f, .. } => b.end_session(&f.session_id, now)?,
            _ => return em_protocol::refuse("internal", "unexpected application path"),
        }
        Ok(self.result_without_broker())
    }
}

impl Registry {
    pub(super) fn intent(&self, change: Change<'_>) -> Result<Intent> {
        Ok(match change {
            Change::Register { name, mode, owner } => {
                if owner.len() > 256 {
                    return Err(Failure::TooLarge);
                }
                ensure(!self.facts.0.prepare("SELECT 1 FROM client_participants WHERE name=?1 UNION ALL SELECT 1 FROM agents
                     WHERE name=?1")?.exists([&name])?)?;
                Intent::Register {
                    id: em_protocol::new_id("par_"),
                    name,
                    owner: owner.into(),
                    mode,
                }
            }
            Change::Retire { name } => {
                let (id, generation, history) = self.meta.query_row(
                    "SELECT participant_id,generation,mode='history' FROM participants WHERE name=?
                     AND status='active'",
                    [&name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                ensure(self.facts.routed(&name, &self.room)? == history)?;
                Intent::Retire {
                    id,
                    name,
                    generation,
                    history,
                }
            }
            Change::Open { open, id, identity } => {
                let generation=self.meta.query_row("SELECT generation FROM participants WHERE participant_id=? AND status='active'",[&id],|r|r.get(0))?;
                let (lease, epoch) = identity.pair();
                Intent::Open {
                    id,
                    generation,
                    name: open.name,
                    host: open.host,
                    grants: open.tasks_from,
                    lease,
                    epoch,
                }
            }
            Change::End { f, evict } => Intent::Stop {
                f: f.clone(),
                evict,
            },
            Change::Expire { unknown } => Intent::Expire { unknown },
        })
    }

    pub(super) fn reserve_intent(&self, seq: i64, intent: &Intent, at: i64) -> Result<()> {
        match intent {
            Intent::Open {
                id, lease, epoch, ..
            } => {
                ensure(
                    !self
                        .facts
                        .0
                        .prepare("SELECT 1 FROM sessions WHERE pid=?")?
                        .exists([lease])?,
                )?;
                ensure(
                    self.meta.execute(
                        "UPDATE activation SET next_lease=next_lease+1 WHERE next_lease=?",
                        [lease],
                    )? == 1,
                )?;
                ensure(
                    self.meta.execute(
                        "UPDATE epoch_floor SET last_reserved=?1 WHERE participant_id=?2 AND
                         last_reserved=?1-1",
                        params![epoch, id],
                    )? == 1,
                )?;
            }
            Intent::Expire { unknown } => {
                let n=self.meta.execute("INSERT INTO expiry_targets SELECT ?,session_id,lease_id,lease_epoch FROM leases
                     WHERE state IN ('online','disconnected') AND (? OR expires_at_broker_ms<=?)",params![seq,unknown,at])?;
                ensure(n <= 256)?;
            }
            _ => {}
        }
        Ok(())
    }
    fn targets(&self, seq: i64, unknown: bool, at: i64) -> Result<Vec<Fence>> {
        // Recompute the eligible set before installation. A missing child
        // must not leave an untracked survivor on an unknown-time restart.
        let mut q = self.meta.prepare(
            "SELECT t.session_id,t.lease_id,t.epoch FROM expiry_targets t JOIN leases l
             ON l.session_id=t.session_id AND l.lease_id=t.lease_id AND
             l.lease_epoch=t.epoch
             WHERE op=? AND (? OR l.expires_at_broker_ms<=?) ORDER BY t.lease_id",
        )?;
        let targets = q
            .query_map(params![seq, unknown, at], |r| {
                Ok(Fence {
                    session_id: r.get(0)?,
                    lease_id: r.get(1)?,
                    lease_epoch: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let (n, missing): (i64, bool) = self.meta.query_row(
            "SELECT (SELECT count(*) FROM expiry_targets WHERE op=?1),EXISTS(
             SELECT 1 FROM leases l WHERE state IN ('online','disconnected') AND (?2 OR
             expires_at_broker_ms<=?3)
             AND NOT EXISTS(SELECT 1 FROM expiry_targets WHERE op=?1 AND
             session_id=l.session_id))",
            params![seq, unknown, at],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure(n == targets.len() as i64 && n <= 256 && !missing)?;
        Ok(targets)
    }
    fn gone(&self, f: &Fence) -> Result<bool> {
        let (name, host): (String, String) = self.meta.query_row(
            "SELECT p.name,l.host_id FROM participants p JOIN leases l USING(participant_id)
             WHERE l.session_id=? AND l.lease_id=? AND l.lease_epoch=? AND
             l.generation=p.generation AND p.status='active'",
            params![f.session_id, f.lease_id, f.lease_epoch],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let gone = self.facts.session(f, &name, &host, false)?;
        ensure(gone || self.facts.session(f, &name, &host, true)?)?;
        Ok(gone)
    }
    pub(super) fn sweep_targets(&self, b: &Broker, seq: i64, unknown: bool, at: i64) -> Result<()> {
        let targets = self.targets(seq, unknown, at)?;
        for f in &targets {
            self.gone(f)?;
        }
        if unknown {
            let live: i64 = self.facts.0.query_row(
                "SELECT count(*) FROM sessions WHERE state<>'gone'",
                [],
                |r| r.get(0),
            )?;
            let mut expected = 0;
            for f in &targets {
                if !self.gone(f)? {
                    expected += 1
                }
            }
            ensure(live == expected)?;
            b.restarted(at / 1000, |_, _| false)
                .map_err(|_| Failure::Unavailable)?;
            cut("restarted");
        }
        for f in &targets {
            if !self.gone(f)? {
                b.end_session(&f.session_id, at / 1000)
                    .map_err(|_| Failure::Unavailable)?;
            }
            cut("expiry_child");
        }
        if unknown {
            b.tick(at / 1000, |_, _| false)
                .map_err(|_| Failure::Unavailable)?;
        }
        Ok(())
    }
    pub(super) fn still_current(&self, intent: &Intent) -> Result<bool> {
        let elapsed =
            i64::try_from(em_clock::elapsed().as_millis()).map_err(|_| Failure::Unavailable)?;
        ensure(elapsed >= self.elapsed_ms)?;
        let now = self
            .now_ms
            .checked_add(elapsed - self.elapsed_ms)
            .ok_or(Failure::Unavailable)?;
        match intent{
            Intent::Set{f,..}|Intent::Checked{f,..}=>Ok(self.meta.prepare("SELECT 1 FROM leases WHERE session_id=? AND state='online' AND heartbeat_ms+?>?
                 AND expires_at_broker_ms>?")?.exists(params![f.session_id,PRESENCE_MS,now,now])?),
            Intent::Open{..}=>Ok(now<self.now_ms+EVICTION_MS),
            Intent::Decide(d)=>self.decision_current(d,now),
            _=>Ok(true),
        }
    }
    pub(super) fn observe(
        &self,
        b: &Broker,
        seq: i64,
        intent: &Intent,
        at: i64,
    ) -> Result<Option<Value>> {
        let db = &self.facts.0;
        let landed = match intent {
            Intent::Register { name, .. } => {
                let exists = b.is_history(name).map_err(|_| Failure::Unavailable)?;
                ensure(self.facts.routed(name, &self.room)? == exists)?;
                exists
            }
            Intent::Retire { name, .. } => {
                ensure(b.is_history(name).map_err(|_| Failure::Unavailable)?)?;
                !self.facts.routed(name, &self.room)?
            }
            Intent::Open {
                id,
                generation,
                name,
                host,
                grants,
                lease,
                epoch,
            } => {
                ensure(
                    self.meta
                        .prepare(
                            "SELECT 1 FROM participants JOIN epoch_floor USING(participant_id)
                             WHERE participant_id=? AND generation=? AND name=? AND status='active' AND
                             last_reserved=?",
                        )?
                        .exists(params![id, generation, name, epoch])?,
                )?;
                let mut stmt = db.prepare(
                    "SELECT
                     s.id,s.agent,s.host,s.tasks_from,s.pid_start,s.state,s.host_ref,a.project
                     FROM sessions s JOIN agents a ON a.name=s.agent WHERE pid=?",
                )?;
                let mut rows = stmt.query([lease])?;
                let Some(r) = rows.next()? else {
                    ensure(
                        !db.prepare("SELECT 1 FROM sessions WHERE agent=? AND state<>'gone'")?
                            .exists([name])?,
                    )?;
                    return Ok(None);
                };
                let sid: String = r.get(0)?;
                let actual: Vec<String> = serde_json::from_str(&r.get::<_, String>(3)?)
                    .map_err(|_| Failure::Unavailable)?;
                ensure(
                    em_protocol::id_ok(&sid, "ses_")
                        && r.get::<_, String>(1)? == *name
                        && r.get::<_, String>(2)? == *host
                        && actual == *grants
                        && r.get::<_, i64>(4)? == *epoch
                        && r.get::<_, String>(5)? == "starting"
                        && r.get::<_, Option<String>>(6)?.is_none()
                        && r.get::<_, String>(7)? == self.room
                        && rows.next()?.is_none(),
                )?;
                let (owed, undecided): (i64, i64) = db.query_row(
                    "SELECT count(*),count(*) FILTER(WHERE state IN ('uncertain','escalated')) FROM
                     obligations
                     WHERE debtor=? AND state IN ('open','accepted','uncertain','escalated')",
                    [name],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                return Ok(Some(
                    json!({"session_id":sid,"lease_id":lease,"lease_epoch":epoch,"expires_at_broker_ms":at+EVICTION_MS,"owed":owed,"undecided":undecided}),
                ));
            }
            Intent::Stop { f, .. } => self.gone(f)?,
            Intent::Expire { unknown } => {
                for f in self.targets(seq, *unknown, at)? {
                    ensure(self.gone(&f)?)?
                }
                true
            }
            Intent::Set {
                f,
                reference,
                before,
                after,
            } => {
                let observed = self.value(f, *reference)?;
                ensure(observed == *before || observed == *after)?;
                observed == *after
            }
            Intent::Checked {
                f,
                seq,
                attempt,
                previous,
                key,
                content,
            } => {
                ensure(!self.gone(f)?)?;
                let (current, n): (i64, i64) = db.query_row(
                    "SELECT attempt,COALESCE((SELECT MAX(no) FROM findings WHERE message_seq=?1 AND
                     attempt=o.attempt),0) FROM obligations o WHERE message_seq=?1",
                    [seq],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                ensure(current == *attempt)?;
                if n == *previous {
                    return Ok(None);
                }
                ensure(n == previous + 1)?;
                let (found, note): (String, String) = db.query_row(
                    "SELECT found,note FROM findings WHERE message_seq=? AND attempt=? AND no=? AND
                     key=?",
                    params![seq, attempt, n, key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                ensure(digest(&json!([found, note])) == *content)?;
                true
            }
            Intent::Decide(d) => self.decision_observed(d)?,
        };
        Ok(landed.then(|| intent.result_without_broker()))
    }

    pub(super) fn install(&self, intent: &Intent, result: &Value, at: i64) -> Result<()> {
        let db = &self.meta;
        match intent {
            Intent::Register {
                id,
                name,
                owner,
                mode,
            } => {
                db.execute(
                    "INSERT INTO participants(participant_id,room_id,name,owner_account_id,mode)
                     VALUES(?,?,?,?,?)",
                    params![id, self.room, name, owner, mode],
                )?;
                let floor = if let Some(t) = self.tracker() {
                    t.access(|db| {
                        Ok(db
                            .query_row("SELECT epoch FROM restores WHERE inc=?", [&t.inc], |r| {
                                r.get::<_, i64>(0)
                            })
                            .optional()?
                            .unwrap_or(0))
                    })?
                } else {
                    0
                };
                db.execute("INSERT INTO epoch_floor VALUES(?,?)", params![id, floor])?;
            }
            Intent::Retire {
                id,
                generation,
                name,
                ..
            } => {
                ensure(
                    db.execute(
                        "UPDATE participants SET status='retired',generation=generation+1 WHERE
                         participant_id=? AND name=? AND status='active' AND generation=?",
                        params![id, name, generation],
                    )? == 1,
                )?;
                db.execute(
                    "DELETE FROM allow_tasks_from WHERE recipient=?1 OR sender=?1",
                    [id],
                )?;
            }
            Intent::Open {
                id,
                generation,
                host,
                lease,
                epoch,
                ..
            } => {
                db.execute(
                    "INSERT INTO leases VALUES(?,?,?,?,?,?,?,?,'online')",
                    params![
                        lease,
                        result["session_id"].as_str(),
                        id,
                        generation,
                        host,
                        epoch,
                        at,
                        at + EVICTION_MS
                    ],
                )?;
            }
            Intent::Stop { f, evict } => {
                ensure(db.execute("UPDATE leases SET state=? WHERE session_id=? AND lease_id=? AND lease_epoch=?
                     AND state IN ('online','disconnected')",
                    params![if *evict{"evicted"}else{"ended"},f.session_id,f.lease_id,f.lease_epoch])?==1)?;
            }
            Intent::Expire { unknown } => {
                let n = db.execute(
                    "UPDATE leases SET state=? WHERE state IN ('online','disconnected') AND
                     session_id IN (SELECT session_id FROM expiry_targets)",
                    [if *unknown { "unknown" } else { "expired" }],
                )?;
                ensure(
                    db.query_row("SELECT COUNT(*) FROM expiry_targets", [], |r| {
                        r.get::<_, i64>(0)
                    })? == n as i64,
                )?;
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn check_postimage(&self, intent: &Intent, value: &Value) -> Result<()> {
        let db = &self.meta;
        ensure(match intent {
            Intent::Register {
                id,
                name,
                owner,
                mode,
            } => db
                .prepare(
                    "SELECT 1 FROM participants WHERE participant_id=? AND name=? AND
                     owner_account_id=? AND mode=? AND generation=1 AND status='active'",
                )?
                .exists(params![id, name, owner, mode])?,
            Intent::Retire { id, generation, .. } => db
                .prepare(
                    "SELECT 1 FROM participants WHERE participant_id=? AND generation=? AND
                     status='retired'",
                )?
                .exists(params![id, generation + 1])?,
            Intent::Open {
                id,
                host,
                lease,
                epoch,
                ..
            } => db
                .prepare(
                    "SELECT 1 FROM leases WHERE participant_id=? AND session_id=? AND host_id=? AND
                     lease_id=? AND lease_epoch=? AND expires_at_broker_ms=? AND state='online'",
                )?
                .exists(params![
                    id,
                    value["session_id"].as_str(),
                    host,
                    lease,
                    epoch,
                    value["expires_at_broker_ms"].as_i64()
                ])?,
            Intent::Stop { f, evict } => db
                .prepare("SELECT 1 FROM leases WHERE session_id=? AND state=?")?
                .exists(params![
                    f.session_id,
                    if *evict { "evicted" } else { "ended" }
                ])?,
            Intent::Expire { unknown } => !db
                .prepare(
                    "SELECT 1 FROM leases JOIN expiry_targets USING(session_id) WHERE state<>?",
                )?
                .exists([if *unknown { "unknown" } else { "expired" }])?,
            _ => true,
        })
    }

    fn value(&self, f: &Fence, reference: bool) -> Result<Value> {
        Ok(self.facts.0.query_row(
            "SELECT host_ref,state,continuations FROM sessions WHERE id=? AND pid=? AND
             pid_start=? AND state<>'gone'",
            params![f.session_id, f.lease_id, f.lease_epoch],
            |r| {
                Ok(if reference {
                    json!(r.get::<_, Option<String>>(0)?)
                } else {
                    json!([r.get::<_, String>(1)?, r.get::<_, i64>(2)?])
                })
            },
        )?)
    }
    pub fn set(
        &self,
        b: &Broker,
        key: &Key,
        f: Fence,
        reference: bool,
        target: String,
    ) -> Result<Answer> {
        let before = self.value(&f, reference)?;
        let after = if reference {
            json!(target)
        } else {
            json!([
                target,
                if target == "blocked" {
                    before[1].clone()
                } else {
                    json!(0)
                }
            ])
        };
        let intent = Intent::Set {
            f: f.clone(),
            reference,
            before,
            after,
        };
        self.execute(
            b,
            key,
            &intent,
            || true,
            |now| {
                if reference {
                    b.set_ref(&f.session_id, &target, now).map(|_| Value::Null)
                } else {
                    b.set_state(&f.session_id, &target).map(|_| Value::Null)
                }
            },
        )
    }
}
