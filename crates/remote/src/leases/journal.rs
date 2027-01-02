//! The room worker holds BEGIN IMMEDIATE at entry and return. A boundary
//! commits one phase and reacquires the writer reservation before proceeding.
//! No other command (including a tick) may run between these phases.
use super::lifecycle::Change;
use super::witness::Intent;
use super::*;
use em_protocol::{Refusal, canonical, sha};
use std::time::Duration;

const ROOM_CAP: i64 = 65_536;
const ACCOUNT_CAP: i64 = 16_384;
const LIVE_CAP: i64 = 256;

pub(super) fn digest(v: &Value) -> Vec<u8> {
    let hex = sha(&canonical(v));
    (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("SHA-256 hex"))
        .collect()
}
pub(super) fn ensure(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Failure::Unavailable)
    }
}

fn bytes(v: &Value, limit: usize) -> Result<Vec<u8>> {
    let data = canonical(v);
    if data.len() > limit {
        Err(Failure::TooLarge)
    } else {
        Ok(data)
    }
}

pub(crate) struct Key {
    method: String,
    id: String,
    account: Vec<u8>,
    actor: Vec<u8>,
    hash: Vec<u8>,
    expires: Duration,
}
impl Key {
    pub(super) fn stop(session: &str) -> Self {
        let mut k = Self::system();
        k.id = format!("stop.{}", sha(session.as_bytes()));
        k.method = "session.evict".into();
        k.hash = digest(&json!(["suspend", session]));
        k
    }
    pub(super) fn system() -> Self {
        let internal = digest(&json!(["system", "expire"]));
        Self {
            method: "system.expire".into(),
            id: "system.expire".into(),
            account: internal.clone(),
            actor: internal.clone(),
            hash: internal,
            expires: Duration::MAX,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Payload {
    Success(Value),
    Refused(String, String),
    Absent,
}
impl Payload {
    fn answer(self) -> Result<Answer> {
        match self {
            Self::Success(value) => Ok(Ok(value)),
            Self::Absent => Err(Failure::NotApplied),
            Self::Refused(name, why) => {
                let code = match name.as_str() {
                    "invalid" => "invalid",
                    "denied" => "denied",
                    "not_yours" => "not_yours",
                    "not_open" => "not_open",
                    "conflict" => "conflict",
                    "rate_limited" => "rate_limited",
                    _ => return Err(Failure::Unavailable),
                };
                Ok(Err(Refusal { code, why }))
            }
        }
    }
    fn encode(&self) -> Result<Vec<u8>> {
        let data = canonical(&json!(self));
        ensure(data.len() <= 2048)?;
        Ok(data)
    }
}

pub(super) fn cut(name: &str) {
    #[cfg(test)]
    if std::env::var("EM_JOURNAL_TEST_CUT").as_deref() == Ok(name)
        && std::env::var_os("EM_JOURNAL_TEST_CHILD").is_some()
    {
        // Process exit, without unwinding, connection closes or checkpoint.
        std::process::exit(86);
    }
    let _ = name;
}

impl Registry {
    pub fn key(
        &self,
        p: &Principal,
        method: &str,
        id: Option<String>,
        body: &Value,
        operator: Option<&str>,
    ) -> Result<Key> {
        let id = id.unwrap_or_default();
        if self.durable() && !em_protocol::id_ok(&id, "op_") && method != "request.checked" {
            return Err(Failure::Denied);
        }
        let actor = if method == "request.checked" {
            json!(["debtor", p.account, body["debtor"]])
        } else if let Some(subject) = operator {
            json!(["operator", p.account, subject])
        } else {
            json!(["host", p.account, p.host])
        };
        Ok(Key {
            method: method.into(),
            id,
            account: digest(&json!(["account", p.account])),
            actor: digest(&actor),
            hash: digest(&json!(["remote/v1", self.room, actor, method, body])),
            expires: p.expires,
        })
    }

    // Entitlement to the target is checked by the method before this lookup.
    // Mutable eligibility (e.g., already ended) is checked only on a miss.
    pub fn replay(&self, key: &Key) -> Result<Option<Answer>> {
        if !self.durable() {
            return Ok(None);
        }
        if let Some(t) = self.tracker()
            && t.access(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM charges WHERE room=? AND op=? AND inc<>?")?
                    .exists(params![t.id, key.id, t.inc])?)
            })?
        {
            return Err(Failure::Conflict);
        }
        let mut stmt = self.meta.prepare(
            "SELECT actor_key,method,request_hash,status,result,state FROM operations WHERE
             room_id=? AND operation_id=?",
        )?;
        let mut rows = stmt.query(params![self.room, key.id])?;
        if let Some(row) = rows.next()? {
            if row.get::<_, Vec<u8>>(0)? != key.actor {
                return Err(Failure::Denied);
            }
            if row.get::<_, String>(1)? != key.method || row.get::<_, Vec<u8>>(2)? != key.hash {
                return Err(Failure::Conflict);
            }
            ensure(matches!(
                row.get::<_, String>(5)?.as_str(),
                "Confirmed" | "Aborted"
            ))?;
            let data: Vec<u8> = row.get(4)?;
            let payload: Payload =
                serde_json::from_slice(&data).map_err(|_| Failure::Unavailable)?;
            ensure(
                row.get::<_, i64>(3)?
                    == if matches!(payload, Payload::Absent) {
                        409
                    } else {
                        200
                    },
            )?;
            self.event(AuditKind::Replay);
            return payload.answer().map(Some);
        }
        Ok(None)
    }

    fn accounting(&self, key: &Key, intent: Option<&Intent>) -> Result<Vec<u8>> {
        if matches!(intent, Some(Intent::Expire { .. })) {
            return Ok(key.account.clone());
        }
        let count = |sql: &str| -> Result<i64> {
            Ok(self.meta.query_row(sql, [&self.room], |r| r.get(0))?)
        };
        let used =
            count("SELECT COUNT(*) FROM operations WHERE room_id=? AND method<>'system.expire'")?;
        let live = count(
            "SELECT COUNT(*) FROM leases l JOIN participants p USING(participant_id) WHERE
             room_id=? AND state IN ('online','disconnected')",
        )?;
        let opening = matches!(intent, Some(Intent::Open { .. }));
        let stopping = matches!(intent, Some(Intent::Stop { .. }));
        let charge = if let Some(Intent::Stop { f, .. }) = intent {
            // An administrator consumes the target owner's reserved stop slot.
            let owner: String = self.meta.query_row(
                "SELECT owner_account_id FROM participants JOIN leases USING(participant_id)
                 WHERE session_id=?",
                [&f.session_id],
                |r| r.get(0),
            )?;
            digest(&json!(["account", owner]))
        } else {
            key.account.clone()
        };
        let account: i64 = self.meta.query_row(
            "SELECT count(*) FROM operations WHERE room_id=? AND account_key=? AND
             method<>'system.expire'",
            params![self.room, charge],
            |r| r.get(0),
        )?;
        let (used, account) = if let Some(t) = self.tracker() {
            t.access(|db| {
                let n: i64 = db.query_row(
                    "SELECT COALESCE((SELECT keys FROM floors WHERE room=?),0)",
                    [&t.id],
                    |r| r.get(0),
                )?;
                let a: i64 = db.query_row(
                    "SELECT count(*) FROM charges WHERE room=? AND account=?",
                    params![t.id, charge],
                    |r| r.get(0),
                )?;
                Ok((used.max(n), account.max(a)))
            })?
        } else {
            (used, account)
        };
        let mut owners = self.meta.prepare(
            "SELECT owner_account_id FROM leases JOIN participants USING(participant_id)
             WHERE state IN ('online','disconnected')",
        )?;
        let mut reserved = 0;
        for owner in owners.query_map([], |r| r.get::<_, String>(0))? {
            if digest(&json!(["account", owner?])) == charge {
                reserved += 1
            }
        }
        // Every live lease reserves one future stop until expired or stopped.
        let cost = if stopping {
            0
        } else if opening {
            2
        } else {
            1
        };
        if !stopping
            && (self.backlogged()?
                || used + live + cost > ROOM_CAP
                || account + reserved + cost > ACCOUNT_CAP)
            || opening && live >= LIVE_CAP
        {
            return Err(Failure::RateLimited);
        }
        Ok(charge)
    }
    pub(super) fn record_meta(
        &self,
        key: &Key,
        value: &Value,
        intent: Option<&Intent>,
    ) -> Result<()> {
        if !self.durable() {
            return Ok(());
        }
        let charge = self.accounting(key, None)?;
        let data = Payload::Success(value.clone()).encode()?;
        self.meta.execute("INSERT INTO
             operations(room_id,account_key,actor_key,method,operation_id,hash_version,request_hash,prepared_ms,state,binding,status,result)
             VALUES(?,?,?,?,?,1,?,?,'Confirmed',?,200,?)",params![self.room,charge,key.actor,key.method,key.id,key.hash,self.now_ms,key.hash,data])?;
        self.reserve_change(&key.id, &charge, intent)?;
        cut("meta_before_commit");
        Ok(())
    }

    pub(super) fn journal_change(
        &mut self,
        b: &Broker,
        key: &Key,
        change: Change<'_>,
    ) -> Result<Value> {
        let intent = self.intent(change)?;
        if intent.meta_only() {
            let result = intent.result_without_broker();
            self.install(&intent, &result, self.now_ms)?;
            self.record_meta(key, &result, Some(&intent))?;
            return Ok(result);
        }
        self.execute(
            b,
            key,
            &intent,
            || true,
            |now| intent.apply(b, &self.room, now),
        )?
        .map_err(|_| Failure::Denied)
    }

    pub(super) fn execute(
        &self,
        b: &Broker,
        key: &Key,
        intent: &Intent,
        guard: impl FnOnce() -> bool,
        apply: impl FnOnce(i64) -> Answer,
    ) -> Result<Answer> {
        ensure(intent.method() == key.method)?;
        let charge = self.accounting(key, Some(intent))?;
        let data = bytes(&json!(intent), 16_384)?;
        let at = self.now_ms;
        let binding = digest(&json!([
            self.room, key.id, key.actor, key.method, key.hash, charge, at, intent
        ]));
        self.meta.execute("INSERT INTO
             operations(room_id,account_key,actor_key,method,operation_id,hash_version,request_hash,prepared_ms,state,binding,intent)
             VALUES(?,?,?,?,?,1,?,?,'Prepared',?,?)",params![self.room,charge,key.actor,key.method,key.id,key.hash,at,binding,data])?;
        let seq = self.meta.last_insert_rowid();
        self.reserve_intent(seq, intent, at)?;
        self.reserve_change(&key.id, &charge, Some(intent))?;
        cut("before_prepare");
        self.boundary()?;
        cut("prepared");
        if !intent.revocation()
            && (!guard()
                || !self.healthy()
                || self.gate.load(std::sync::atomic::Ordering::Acquire) != 0
                || key.expires <= em_clock::wall()
                || !self.still_current(intent)?)
        {
            self.abort(seq, intent, Payload::Absent)?;
            return Err(Failure::NotApplied);
        }
        let applied = if let Intent::Expire { unknown, .. } = intent {
            self.sweep_targets(b, seq, *unknown, at)?;
            Value::Null
        } else {
            match apply(at / 1000) {
                Ok(result) => result,
                Err(e) if e.code == "internal" => return Err(Failure::Unavailable),
                Err(e) => {
                    ensure(self.observe(b, seq, intent, at)?.is_none())?;
                    return self
                        .abort(seq, intent, Payload::Refused(e.code.to_owned(), e.why))?
                        .answer();
                }
            }
        };
        cut("broker_commit");
        let value = self
            .observe(b, seq, intent, at)?
            .ok_or(Failure::Unavailable)?;
        // Prove that reconstruction and the actual live result agree.
        if matches!(intent, Intent::Open { .. }) {
            ensure(
                applied["session"] == value["session_id"]
                    && applied["owed"] == value["owed"]
                    && applied["undecided"] == value["undecided"],
            )?;
        } else {
            ensure(applied == value)?;
        }
        self.complete(b, seq, intent, at, value, None)
    }

    fn abort(&self, seq: i64, intent: &Intent, payload: Payload) -> Result<Payload> {
        self.audit(seq, intent)?;
        ensure(
            self.meta.execute(
                "UPDATE operations SET state='Aborted',status=?,result=?,intent=NULL WHERE seq=?
                 AND state='Prepared'",
                params![
                    if matches!(payload, Payload::Absent) {
                        409
                    } else {
                        200
                    },
                    payload.encode()?,
                    seq
                ],
            )? == 1,
        )?;
        self.boundary()?;
        Ok(payload)
    }

    fn complete(
        &self,
        b: &Broker,
        seq: i64,
        intent: &Intent,
        at: i64,
        value: Value,
        saved: Option<Vec<u8>>,
    ) -> Result<Answer> {
        let witness = bytes(&value, 2048).map_err(|_| Failure::Unavailable)?;
        if let Some(saved) = saved {
            ensure(witness == saved)?;
        } else {
            ensure(
                self.meta.execute(
                    "UPDATE operations SET state='BrokerApplied',witness=? WHERE seq=? AND state IN
                     ('Prepared','Reconciliation')",
                    params![witness, seq],
                )? == 1,
            )?;
            self.boundary()?;
            cut("applied");
        }
        ensure(self.observe(b, seq, intent, at)? == Some(value.clone()))?;
        self.install(intent, &value, at)?;
        self.audit(seq, intent)?;
        let payload = Payload::Success(value);
        ensure(
            self.meta.execute(
                "UPDATE operations SET state='MetadataCommitted',status=200,result=? WHERE seq=?
                 AND state IN ('BrokerApplied','Reconciliation')",
                params![payload.encode()?, seq],
            )? == 1,
        )?;
        cut("metadata_before_commit");
        self.boundary()?;
        cut("metadata_committed");
        self.confirm(seq, intent)?;
        payload.answer()
    }

    fn confirm(&self, seq: i64, intent: &Intent) -> Result<()> {
        if matches!(intent, Intent::Expire { .. }) {
            self.meta
                .execute("DELETE FROM expiry_targets WHERE op=?", [seq])?;
            cut("expiry_cleanup");
            ensure(
                self.meta.execute(
                    "DELETE FROM operations WHERE seq=? AND method='system.expire' AND
                     state='MetadataCommitted'",
                    [seq],
                )? == 1,
            )?;
        } else {
            ensure(
                self.meta.execute(
                    "UPDATE operations SET state='Confirmed',intent=NULL,witness=NULL WHERE seq=?
                     AND state='MetadataCommitted'",
                    [seq],
                )? == 1,
            )?;
        }
        self.boundary()?;
        cut("confirmed");
        Ok(())
    }

    pub(super) fn recover(&self, b: &Broker) -> Result<()> {
        struct Pending {
            seq: i64,
            state: String,
            method: String,
            at: i64,
            data: Vec<u8>,
            saved: Option<Vec<u8>>,
            result: Option<Vec<u8>>,
            binding: Vec<u8>,
            id: String,
            actor: Vec<u8>,
            hash: Vec<u8>,
            charge: Vec<u8>,
        }
        let pending = self
            .meta
            .query_row(
                "SELECT seq,state,method,prepared_ms,intent,witness,result,binding,
                 operation_id,actor_key,request_hash,account_key
                 FROM operations WHERE room_id=? AND state NOT IN ('Confirmed','Aborted')",
                [&self.room],
                |r| {
                    Ok(Pending {
                        seq: r.get(0)?,
                        state: r.get(1)?,
                        method: r.get(2)?,
                        at: r.get(3)?,
                        data: r.get(4)?,
                        saved: r.get(5)?,
                        result: r.get(6)?,
                        binding: r.get(7)?,
                        id: r.get(8)?,
                        actor: r.get(9)?,
                        hash: r.get(10)?,
                        charge: r.get(11)?,
                    })
                },
            )
            .optional()?;
        let Some(Pending {
            seq,
            state,
            method,
            at,
            data,
            saved,
            result,
            binding,
            id,
            actor,
            hash,
            charge,
        }) = pending
        else {
            return Ok(());
        };
        self.event(AuditKind::Recovery);
        let intent: Intent = serde_json::from_slice(&data).map_err(|_| Failure::Unavailable)?;
        ensure(
            intent.method() == method
                && at <= self.now_ms
                && binding
                    == digest(&json!([
                        self.room, id, actor, method, hash, charge, at, intent
                    ])),
        )?;
        self.meta
            .execute("UPDATE operations SET recovered=1 WHERE seq=?", [seq])?;
        if state == "MetadataCommitted" {
            let value = self
                .observe(b, seq, &intent, at)?
                .ok_or(Failure::Unavailable)?;
            ensure(
                saved == Some(canonical(&value))
                    && result == Some(Payload::Success(value.clone()).encode()?),
            )?;
            self.check_postimage(&intent, &value)?;
            if let Intent::Decide(d) = &intent {
                self.check_audit(seq, d)?;
            }
            return self.confirm(seq, &intent);
        }
        if saved.is_none() && !intent.revocation() && self.observe(b, seq, &intent, at)?.is_none() {
            self.abort(seq, &intent, Payload::Absent)?;
            return Ok(());
        }
        ensure(
            self.meta.execute(
                "UPDATE operations SET state='Reconciliation' WHERE seq=? AND state IN
                 ('Prepared','BrokerApplied','Reconciliation')",
                [seq],
            )? == 1,
        )?;
        self.boundary()?;
        cut("recovering");
        if let Intent::Expire { unknown, .. } = intent {
            if saved.is_none() {
                self.sweep_targets(b, seq, unknown, at)?;
            }
        } else if saved.is_none()
            && intent.revocation()
            && self.observe(b, seq, &intent, at)?.is_none()
        {
            intent
                .apply(b, &self.room, at / 1000)
                .map_err(|_| Failure::Unavailable)?;
        }
        let value = self
            .observe(b, seq, &intent, at)?
            .ok_or(Failure::Unavailable)?;
        self.complete(b, seq, &intent, at, value, saved)?
            .map_err(|_| Failure::Unavailable)?;
        Ok(())
    }
}
