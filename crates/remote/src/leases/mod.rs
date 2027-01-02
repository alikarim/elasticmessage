//! One serialized room, with a separate owner registry and server-clock leases.
mod directory;
mod journal;
mod managed;
mod operator;
mod snapshot;
mod witness;
use crate::{EvidencePolicy, RetryContext, RetryProof, rpc::Answer};
pub(crate) use directory::Directory;
pub use directory::OpenMode;
pub(crate) use journal::Key;
pub(crate) use operator::operator;
mod facts;
mod lifecycle;

use crate::{Failure, Principal};
use em_broker::{Broker, Caller, Open};
use facts::Facts;
pub(crate) use lifecycle::CrossStore;
#[cfg(test)]
pub(crate) use lifecycle::CrossStore::Disposable;
pub(crate) use lifecycle::Setup;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

/// Bounded, room-local telemetry for the embedding operator. No wire data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditEvent {
    pub broker_ms: i64,
    pub kind: AuditKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditKind {
    Denied,
    Conflict,
    Replay,
    Recovery,
    RateLimited,
}

type Result<T> = std::result::Result<T, Failure>;
const MAX_ID: i64 = (1 << 53) - 1;
pub(crate) const PRESENCE_MS: i64 = 20_000;
pub(crate) const EVICTION_MS: i64 = 300_000;
pub(crate) const PER_OBLIGATION: i64 = 16;
pub(crate) const PER_ROOM: i64 = 256;
const LIVE: &str = "state IN ('online','disconnected')";

impl From<rusqlite::Error> for Failure {
    fn from(_: rusqlite::Error) -> Self {
        Self::Unavailable
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fence {
    pub session_id: String,
    pub lease_id: i64,
    pub lease_epoch: i64,
}

pub(crate) enum LivenessIdentity {
    RemoteLease { lease_id: i64, epoch: i64 },
}
impl LivenessIdentity {
    fn pair(self) -> (i64, i64) {
        match self {
            Self::RemoteLease { lease_id, epoch } => (lease_id, epoch),
        }
    }
}
impl Fence {
    fn identity(&self) -> LivenessIdentity {
        LivenessIdentity::RemoteLease {
            lease_id: self.lease_id,
            epoch: self.lease_epoch,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Note {
    operation_id: String,
    obligation_id: String,
    session_id: String,
    attempt: i64,
    note: String,
}

pub(crate) struct Registry {
    meta: Connection,
    facts: Facts,
    adapter: CrossStore,
    room: String,
    pub now_ms: i64,
    elapsed_ms: i64,
    pub revision: i64,
    failed: bool,
    pub(crate) gate: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    audit_events: std::cell::RefCell<std::collections::VecDeque<AuditEvent>>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Participant {
    Register {
        name: String,
        mode: String,
    },
    Grants {
        name: String,
        allow_tasks_from: Vec<String>,
    },
    Retire {
        name: String,
    },
}

impl Registry {
    pub fn event(&self, kind: AuditKind) {
        let mut events = self.audit_events.borrow_mut();
        if events.len() == 256 {
            events.pop_front();
        }
        events.push_back(AuditEvent {
            broker_ms: self.now_ms,
            kind,
        });
    }

    pub fn recent_events(&self) -> Vec<AuditEvent> {
        self.audit_events.borrow().iter().copied().collect()
    }

    pub fn participant(
        &mut self,
        b: &Broker,
        p: &Principal,
        admin: bool,
        action: Participant,
        key: &Key,
    ) -> Result<Value> {
        let result = match action {
            Participant::Register { name, mode } => {
                if !em_protocol::name_ok(&name)
                    || matches!(name.as_str(), "broker" | "user")
                    || !matches!(mode.as_str(), "agent" | "history")
                    || self
                        .meta
                        .prepare("SELECT 1 FROM participants WHERE name=?")?
                        .exists([&name])?
                {
                    return Err(Failure::Denied);
                }
                self.apply(
                    b,
                    key,
                    lifecycle::Change::Register {
                        name,
                        mode,
                        owner: &p.account,
                    },
                )?
            }
            Participant::Retire { name } => {
                if !admin
                    || !self
                        .meta
                        .prepare("SELECT 1 FROM participants WHERE name=? AND status='active'")?
                        .exists([&name])?
                    || self.live(&name)?.is_some()
                    || self.facts.busy(&name)?
                {
                    return Err(Failure::Denied);
                }
                self.apply(b, key, lifecycle::Change::Retire { name })?
            }
            Participant::Grants {
                name,
                allow_tasks_from,
            } => {
                let recipient = self.owned(&name, &p.account, "agent")?;
                let epoch = self.next_epoch(&recipient)?;
                if allow_tasks_from.len() > 128 {
                    return Err(Failure::TooLarge);
                }
                let tx = self.meta.savepoint()?;
                let mut senders = HashSet::new();
                for sender in allow_tasks_from {
                    let id: String = tx
                        .query_row(
                            "SELECT participant_id FROM participants WHERE name=? AND mode='agent'
                        AND status='active' AND owner_account_id<>?",
                            params![sender, p.account],
                            |r| r.get(0),
                        )
                        .optional()?
                        .ok_or(Failure::Denied)?;
                    if !senders.insert(id.clone()) {
                        return Err(Failure::Denied);
                    }
                    // A newly added or re-added grant starts at the next open.
                    // Keeping a grant across edits preserves its original epoch.
                    tx.execute(
                        "INSERT INTO allow_tasks_from VALUES(?,?,?) ON CONFLICT DO NOTHING",
                        params![recipient, id, epoch],
                    )?;
                }
                tx.execute(
                    "DELETE FROM allow_tasks_from WHERE recipient=?
                     AND sender NOT IN (SELECT value FROM json_each(?))",
                    params![recipient, json!(senders).to_string()],
                )?;
                tx.commit()?;
                self.record_meta(key, &Value::Null, None)?;
                Value::Null
            }
        };
        self.revision += 1;
        Ok(result)
    }

    pub fn owned(&self, name: &str, account: &str, mode: &str) -> Result<String> {
        self.meta
            .query_row(
                "SELECT participant_id FROM participants WHERE name=? AND owner_account_id=?
            AND mode=? AND status='active'",
                params![name, account, mode],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Failure::Denied)
    }

    fn next_epoch(&self, id: &str) -> Result<i64> {
        let sql = if self.durable() {
            "SELECT last_reserved+1 FROM epoch_floor WHERE participant_id=?"
        } else {
            "SELECT COALESCE(MAX(lease_epoch),0)+1 FROM leases WHERE participant_id=?"
        };
        let n: i64 = self.meta.query_row(sql, [id], |r| r.get(0))?;
        if n > MAX_ID {
            return Err(Failure::Unavailable);
        }
        Ok(n)
    }

    // Use the same predicate to form the broker list at open and to
    // recheck one sender at dispatch. Avoid building a list for each peer.
    const PERMITTED: &str = "SELECT s.name FROM participants s JOIN participants t ON t.name=?1
        WHERE t.status='active' AND t.mode='agent' AND s.status='active' AND s.mode='agent' AND s.name<>t.name
        AND (s.owner_account_id=t.owner_account_id OR EXISTS(SELECT 1 FROM allow_tasks_from g
          WHERE g.recipient=t.participant_id AND g.sender=s.participant_id AND g.first_epoch<=?2))";

    fn permitted(
        &self,
        target: &str,
        epoch: i64,
        subset: Option<&[String]>,
    ) -> Result<Vec<String>> {
        // Bound the expanded default, even in rooms with many retired hosts.
        let mut stmt = self.meta.prepare(&format!(
            "{} AND (?3 IS NULL OR s.name IN (SELECT value FROM json_each(?3)))
             ORDER BY s.name LIMIT 257",
            Self::PERMITTED
        ))?;
        let selected = subset.map(|v| json!(v).to_string());
        let senders = stmt
            .query_map(params![target, epoch, selected], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        if senders.len() > 256 {
            return Err(Failure::TooLarge);
        }
        if subset.is_some_and(|v| v != senders) {
            return Err(Failure::Denied);
        }
        Ok(senders)
    }

    pub fn can_task(&self, target: &str, sender: &str) -> Result<bool> {
        let Some(f) = self.live(target)? else {
            return Ok(false);
        };
        Ok(self.facts.accepts(target, sender)?
            && self
                .meta
                .prepare(&format!("{} AND s.name=?3", Self::PERMITTED))?
                .exists(params![target, f.lease_epoch, sender])?)
    }

    pub fn active_recipient(&self, name: &str) -> Result<bool> {
        Ok(self
            .meta
            .prepare("SELECT 1 FROM participants WHERE name=? AND status='active'")?
            .exists([name])?)
    }

    pub fn open(
        &mut self,
        b: &Broker,
        p: &Principal,
        name: String,
        subset: Option<Vec<String>>,
        key: &Key,
    ) -> Result<Value> {
        let id = self.owned(&name, &p.account, "agent")?;
        if self.live(&name)?.is_some() {
            return Err(Failure::Denied);
        }
        let lease_epoch = self.next_epoch(&id)?;
        let lease_id: i64 = self.meta.query_row(
            if self.durable() {
                "SELECT next_lease FROM activation"
            } else {
                "SELECT COALESCE(MAX(lease_id),0)+1 FROM leases"
            },
            [],
            |r| r.get(0),
        )?;
        if lease_id > MAX_ID {
            return Err(Failure::Unavailable);
        }
        let allowed = self.permitted(&name, lease_epoch, subset.as_deref())?;
        let open = Open {
            name,
            project: self.room.clone(),
            host: p.host.clone().ok_or(Failure::Denied)?,
            host_ref: None,
            tasks_from: allowed,
        };
        let identity = LivenessIdentity::RemoteLease {
            lease_id,
            epoch: lease_epoch,
        };
        self.apply(b, key, lifecycle::Change::Open { open, id, identity })
    }

    pub fn live(&self, name: &str) -> Result<Option<Fence>> {
        let sql = format!(
            "SELECT session_id,lease_id,lease_epoch FROM leases l
             JOIN participants p USING(participant_id)
             WHERE p.name=? AND {LIVE} AND p.status='active' AND p.generation=l.generation"
        );
        Ok(self
            .meta
            .query_row(&sql, [name], |r| {
                Ok(Fence {
                    session_id: r.get(0)?,
                    lease_id: r.get(1)?,
                    lease_epoch: r.get(2)?,
                })
            })
            .optional()?)
    }

    pub fn for_eviction(&self, session: &str) -> Result<Fence> {
        self.meta
            .query_row(
                "SELECT lease_id,lease_epoch FROM leases WHERE session_id=?",
                [session],
                |row| {
                    Ok(Fence {
                        session_id: session.to_owned(),
                        lease_id: row.get(0)?,
                        lease_epoch: row.get(1)?,
                    })
                },
            )
            .optional()?
            .ok_or(Failure::StaleEpoch)
    }

    // Require positive proof of both bindings. Broker::caller alone defaults
    // to Operator on an unknown tuple and does not authenticate remote peers.
    pub fn authorize(
        &self,
        b: &Broker,
        p: &Principal,
        f: &Fence,
        grace: bool,
        evict: bool,
    ) -> Result<Caller> {
        if !em_protocol::id_ok(&f.session_id, "ses_")
            || !(1..=MAX_ID).contains(&f.lease_epoch)
            || !(1..=MAX_ID).contains(&f.lease_id)
        {
            return Err(Failure::Denied);
        }
        // A foreign session and an unknown ID give the same denial. Only
        // a bound supervisor (or an evicting admin) gets a stale reason.
        let sql = "SELECT p.name,l.host_id,l.state,l.expires_at_broker_ms,l.heartbeat_ms,
                   (p.status='active' AND p.generation=l.generation AND l.lease_id=?1 AND l.lease_epoch=?2)
                   FROM leases l JOIN participants p USING(participant_id)
                   WHERE l.session_id=?3 AND p.mode='agent'
                   AND (?4 OR (p.owner_account_id=?5 AND l.host_id=?6))";
        let mut stmt = self.meta.prepare(sql)?;
        let mut rows = stmt.query(params![
            f.lease_id,
            f.lease_epoch,
            f.session_id,
            evict,
            p.account,
            p.host
        ])?;
        let row = rows.next()?.ok_or(Failure::Denied)?;
        let name: String = row.get(0)?;
        let host: String = row.get(1)?;
        let state: String = row.get(2)?;
        let expires: i64 = row.get(3)?;
        let heartbeat: i64 = row.get(4)?;
        let current: bool = row.get(5)?;
        if !current
            || self.now_ms >= expires
            || !matches!(state.as_str(), "online" | "disconnected")
        {
            return Err(Failure::StaleEpoch);
        }
        if !grace && (state != "online" || self.now_ms - heartbeat >= PRESENCE_MS) {
            return Err(Failure::Denied);
        }
        let expected = Caller::Agent {
            session: f.session_id.clone(),
            name: name.clone(),
        };
        if !self.facts.session(f, &name, &host, true)?
            || b.caller(&[f.identity().pair()])
                .map_err(|_| Failure::Unavailable)?
                != expected
        {
            return Err(Failure::Unavailable);
        }
        Ok(expected)
    }

    pub fn heartbeat(&mut self, f: &Fence) -> Result<Value> {
        let expiry = self.now_ms + EVICTION_MS;
        let state: String = self.meta.query_row(
            "SELECT state FROM leases WHERE session_id=?",
            [&f.session_id],
            |r| r.get(0),
        )?;
        let sql = format!(
            "UPDATE leases SET state='online',heartbeat_ms=?1,expires_at_broker_ms=?2
             WHERE session_id=?3 AND lease_id=?4 AND lease_epoch=?5 AND {LIVE}
             AND expires_at_broker_ms>?1"
        );
        let n = self.meta.execute(
            &sql,
            params![self.now_ms, expiry, f.session_id, f.lease_id, f.lease_epoch],
        )?;
        if n != 1 {
            return Err(Failure::StaleEpoch);
        }
        if state == "disconnected" {
            self.revision += 1
        }
        Ok(json!({"expires_at_broker_ms":expiry}))
    }

    pub fn end(&mut self, b: &Broker, f: &Fence, evict: bool, key: &Key) -> Result<Value> {
        self.apply(b, key, lifecycle::Change::End { f, evict })
    }

    pub fn overlay(&self, target: &str, sender: Option<&str>) -> Result<Value> {
        let (owner, host, presence): (String, Option<String>, String) = self.meta.query_row(
            &format!(
                "SELECT p.owner_account_id,l.host_id,COALESCE(l.state,'ended') FROM participants p
            LEFT JOIN leases l ON p.participant_id=l.participant_id AND {LIVE} WHERE p.name=?"
            ),
            [target],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let can = sender
            .map(|s| self.can_task(target, s))
            .transpose()?
            .unwrap_or(false);
        Ok(json!({"owner":owner,"host":host,"presence":presence,"can_task":can}))
    }

    pub fn outstanding(&self, name: &str, after: i64, limit: usize) -> Result<Value> {
        self.facts.outstanding(name, after, limit)
    }

    pub fn debtor(&self, id: &str, name: &str) -> Result<bool> {
        self.facts.debtor(id, name)
    }

    pub fn note(&mut self, p: &Principal, n: Note, key: &Key) -> Result<Value> {
        if !em_protocol::id_ok(&n.session_id, "ses_")
            || !em_protocol::id_ok(&n.operation_id, "op_")
            || !em_protocol::id_ok(&n.obligation_id, "msg_")
            || !(1..=MAX_ID).contains(&n.attempt)
            || n.note.trim().is_empty()
            || n.note.contains('\0')
            || n.note.chars().count() > 4000
        {
            return Err(Failure::Denied);
        }
        if let Some(t) = self.tracker() {
            let id: i64 = self
                .meta
                .query_row(
                    "SELECT lease_id FROM leases WHERE session_id=?",
                    [&n.session_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(Failure::Denied)?;
            if t.access(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM restores WHERE inc=? AND lease>=?")?
                    .exists(params![t.inc, id])?)
            })? {
                return Err(Failure::Denied);
            }
        }
        let name: String = self
            .meta
            .query_row(
                "SELECT p.name FROM leases l JOIN participants p USING(participant_id)
            WHERE l.session_id=? AND p.owner_account_id=? AND l.host_id=? AND p.mode='agent'
            AND l.state IN ('ended','expired','evicted','unknown')",
                params![n.session_id, p.account, p.host],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Failure::Denied)?;
        if !self
            .facts
            .claimed(&n.obligation_id, &name, &n.session_id, n.attempt)?
        {
            return Err(Failure::Denied);
        }
        let id = em_protocol::new_id("note_");
        let inserted = self.meta.execute(
            "INSERT INTO reconciliation
             SELECT ?1,?2,?3,?4,?5,?6,?7
             WHERE (SELECT COUNT(*) FROM reconciliation WHERE obligation_id=?4)<?8
             AND (SELECT COUNT(*) FROM reconciliation)<?9",
            params![
                id,
                n.session_id,
                n.operation_id,
                n.obligation_id,
                n.attempt,
                self.now_ms,
                n.note,
                PER_OBLIGATION,
                PER_ROOM
            ],
        )?;
        if inserted == 0 {
            return Err(Failure::RateLimited);
        }
        let result = json!({"note_id":id});
        self.record_meta(key, &result, None)?;
        Ok(result)
    }
}
