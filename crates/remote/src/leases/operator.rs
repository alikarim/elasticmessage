//! Operator access is independent of supervision, administration and history.
use super::journal::{digest, ensure};
use super::witness::Intent;
use super::*;
use crate::{
    agent::Checked,
    room::{Access, State},
};
use em_protocol::{canonical, sha};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    id: String,
    after: Option<usize>,
    snapshot: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    id: String,
    attempt: i64,
    findings: i64,
    snapshot: String,
    proof: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    pub(super) id: String,
    seq: i64,
    event: i64,
    pub(super) attempt: i64,
    // Fixed for both proof checks. The reservation may burn the next
    // attempt between checks. Only the snapshot hash goes in the journal.
    #[serde(skip)]
    through: i64,
    findings: i64,
    debtor: String,
    sender: String,
    task: bool,
    state: String,
    pub retry: bool,
    snapshot: String,
    kind: String,
    proof: Option<Vec<u8>>,
}

struct Review {
    decision: Decision,
    records: Vec<Value>,
    grant: bool,
}

impl Review {
    fn page(&self, p: Inspect) -> Result<Value> {
        let after = p.after.unwrap_or_default();
        let d = &self.decision;
        if after > self.records.len()
            || (after > 0 || p.snapshot.is_some()) && p.snapshot.as_ref() != Some(&d.snapshot)
        {
            return Err(Failure::Conflict);
        }
        let mut page = json!({"id":d.id,"debtor":d.debtor,"sender":d.sender,"state":d.state,
            "attempt":d.attempt,"through_attempt":d.through,"findings_total":d.findings,"snapshot":d.snapshot,
            "can_task":self.grant,"records":[],"next":null});
        let mut size = canonical(&page).len() + 32;
        for (n, record) in self.records.iter().enumerate().skip(after) {
            size += canonical(record).len() + 1;
            if size > 192 * 1024 {
                if n == after {
                    return Err(Failure::TooLarge);
                }
                page["next"] = json!(n);
                break;
            }
            page["records"]
                .as_array_mut()
                .expect("array")
                .push(record.clone());
        }
        Ok(page)
    }
}

impl Registry {
    fn review(&self, id: &str, account: &str, delegate: bool, revision: u64) -> Result<Review> {
        if !em_protocol::id_ok(id, "msg_") {
            return Err(Failure::Denied);
        }
        let mut d = self
            .facts
            .0
            .query_row(
                "SELECT o.message_seq,o.debtor,m.sender,m.kind='task',o.state,o.attempt,
                 (SELECT COALESCE(MAX(n),0) FROM obligation_events WHERE
                 message_seq=o.message_seq),
                 (SELECT COALESCE(MAX(no),0) FROM findings WHERE message_seq=o.message_seq AND
                 attempt=o.attempt)
                 FROM obligations o JOIN messages m ON m.seq=o.message_seq WHERE m.id=?",
                [id],
                |r| {
                    Ok(Decision {
                        id: id.into(),
                        seq: r.get(0)?,
                        debtor: r.get(1)?,
                        sender: r.get(2)?,
                        task: r.get(3)?,
                        state: r.get(4)?,
                        attempt: r.get(5)?,
                        through: 0,
                        event: r.get(6)?,
                        findings: r.get(7)?,
                        retry: false,
                        snapshot: String::new(),
                        kind: "none".into(),
                        proof: None,
                    })
                },
            )
            .optional()?
            .ok_or(Failure::Denied)?;
        if !self
            .meta
            .prepare("SELECT 1 FROM participants WHERE name=? AND (owner_account_id=? OR ?)")?
            .exists(params![d.debtor, account, delegate])?
        {
            return Err(Failure::Denied);
        }
        let grant = d.task && self.can_task(&d.debtor, &d.sender)?;
        let grants: i64 = self.meta.query_row(
            "SELECT COALESCE(MAX(seq),0) FROM operations WHERE method='participant.grants'
             AND state='Confirmed'",
            [],
            |r| r.get(0),
        )?;
        let mut q = self.facts.0.prepare(
            "SELECT no,found,note,at FROM findings WHERE message_seq=? AND attempt=? ORDER
             BY no",
        )?;
        let mut records = q
            .query_map(params![d.seq, d.attempt], |r| {
                Ok(
                    json!({"no":r.get::<_,i64>(0)?,"found":r.get::<_,String>(1)?,
            "note":r.get::<_,String>(2)?,"at":r.get::<_,i64>(3)?}),
                )
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut q = self.meta.prepare(
            "SELECT note_id,operation_id,session_id,attempt,received_ms,note FROM
             reconciliation WHERE obligation_id=? ORDER BY rowid",
        )?;
        for item in q.query_map([id],|r|Ok(json!({"note_id":r.get::<_,String>(0)?,"operation_id":r.get::<_,String>(1)?,
            "session_id":r.get::<_,String>(2)?,"attempt":r.get::<_,i64>(3)?,"received_ms":r.get::<_,i64>(4)?,"note":r.get::<_,String>(5)?})))?{
            records.push(item?);
        }
        d.through = self.through(id, d.attempt)?;
        d.snapshot = sha(&canonical(&json!([
            self.room,
            self.directory()?.incarnation(),
            d.through,
            account,
            delegate,
            revision,
            d,
            grant,
            grants,
            self.live(&d.debtor)?,
            records
        ])));
        Ok(Review {
            decision: d,
            records,
            grant,
        })
    }

    fn proof(&self, d: &Decision, subject: &str, reference: &str) -> Result<(String, Vec<u8>)> {
        if reference.trim().is_empty()
            || reference.len() > 256
            || reference.chars().any(char::is_control)
        {
            return Err(Failure::Denied);
        }
        let ctx = RetryContext {
            room: &self.room,
            operator: subject,
            obligation: &d.id,
            incarnation: self.directory()?.incarnation(),
            through_attempt: d.through as u64,
            debtor: &d.debtor,
            attempt: d.attempt as u64,
            snapshot: &d.snapshot,
        };
        if let Some(t) = self.tracker()
            && t.access(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM proofs WHERE room=? AND digest=? AND inc<>?")?
                    .exists(params![self.room, sha(reference.as_bytes()), t.inc])?)
            })?
        {
            return Err(Failure::Denied);
        }
        let proof = self
            .directory()?
            .evidence
            .verify(&ctx, reference)
            .ok_or(Failure::Denied)?;
        let (kind, material) = match proof {
            RetryProof::Dedup { effect_key }
                if !effect_key.trim().is_empty()
                    && effect_key.len() <= 256
                    && (self.tracker().is_none() || effect_key == d.id) =>
            {
                ("dedup", json!(effect_key))
            }
            RetryProof::QuiescentThenAbsent {
                barrier,
                quiescent_at,
                absent_at,
            } if !barrier.trim().is_empty() && barrier.len() <= 256 && quiescent_at < absent_at => {
                (
                    "quiescent_then_absent",
                    json!([barrier, quiescent_at, absent_at]),
                )
            }
            _ => return Err(Failure::Denied),
        };
        Ok((
            kind.into(),
            digest(&json!([kind, reference, material, d.snapshot])),
        ))
    }

    pub(super) fn decision_current(&self, d: &Decision, now: i64) -> Result<bool> {
        if !d.retry || !d.task {
            return Ok(true);
        }
        Ok(self.can_task(&d.debtor, &d.sender)?
            && self
                .meta
                .prepare(
                    "SELECT 1 FROM leases JOIN participants USING(participant_id)
                     WHERE name=? AND state='online' AND heartbeat_ms+?>? AND expires_at_broker_ms>?",
                )?
                .exists(params![d.debtor, PRESENCE_MS, now, now])?)
    }

    pub(super) fn decision_observed(&self, d: &Decision) -> Result<bool> {
        let db = &self.facts.0;
        let (state, attempt): (String, i64) = db.query_row(
            "SELECT o.state,o.attempt FROM obligations o JOIN messages m ON
             m.seq=o.message_seq
             WHERE m.id=? AND m.seq=? AND o.debtor=? AND m.sender=?",
            params![d.id, d.seq, d.debtor, d.sender],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut q = db.prepare(
            "SELECT event,cause FROM obligation_events WHERE message_seq=? AND n>? ORDER BY
             n",
        )?;
        let events = q
            .query_map(params![d.seq, d.event], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let expected = if d.retry { "retried" } else { "cancelled" };
        let mut applied = false;
        let mut observed = d.state.clone();
        for (event, cause) in events {
            if event == expected && cause == "operator" && !applied {
                applied = true
            } else {
                ensure(
                    cause == "broker"
                        && !applied
                        && matches!(event.as_str(), "expired" | "uncertain" | "escalated"),
                )?;
                observed = event;
            }
        }
        if applied {
            ensure(if d.retry {
                attempt == d.attempt + 1 && state == "open"
            } else {
                attempt == d.attempt && state == "cancelled"
            })?
        } else {
            ensure(attempt == d.attempt && state == observed)?
        }
        Ok(applied)
    }
    pub(super) fn check_audit(&self, seq: i64, d: &Decision) -> Result<()> {
        ensure(
            self.meta
                .prepare(
                    "SELECT 1 FROM decision_audit WHERE op=? AND obligation_id=? AND attempt=?
                     AND findings_total=? AND snapshot_hash=? AND proof_kind=? AND proof_digest IS ?",
                )?
                .exists(params![
                    seq,
                    d.id,
                    d.attempt,
                    d.findings,
                    digest(&json!(d.snapshot)),
                    d.kind,
                    d.proof
                ])?,
        )
    }

    pub(super) fn audit(&self, seq: i64, intent: &Intent) -> Result<()> {
        if let Intent::Decide(d) = intent {
            self.meta.execute(
                "INSERT INTO decision_audit VALUES(?,?,?,?,?,?,?,?)",
                params![
                    seq,
                    d.id,
                    d.attempt,
                    d.findings,
                    digest(&json!(d.snapshot)),
                    d.kind,
                    d.proof,
                    self.now_ms
                ],
            )?;
        }
        Ok(())
    }

    pub fn checked(
        &self,
        b: &Broker,
        p: &Principal,
        c: &Caller,
        f: Fence,
        q: Checked,
    ) -> Result<Answer> {
        let Caller::Agent { name, .. } = c else {
            return Err(Failure::Denied);
        };
        if q.attempt > MAX_ID as u64
            || !em_protocol::id_ok(&q.id, "msg_")
            || q.key.is_empty()
            || q.key.chars().count() > 64
        {
            return Err(Failure::Denied);
        }
        let (seq, attempt, previous): (i64, i64, i64) = self.facts.0.query_row(
            "SELECT message_seq,attempt,
             COALESCE((SELECT MAX(no) FROM findings WHERE message_seq=o.message_seq AND
             attempt=o.attempt),0)
             FROM obligations o JOIN messages m ON m.seq=o.message_seq WHERE m.id=? AND
             debtor=?",
            params![q.id, name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if q.attempt as i64 != attempt {
            return Ok(em_protocol::refuse(
                "not_open",
                "this is about an older or unknown attempt",
            ));
        }
        let debtor = self.owned(name, &p.account, "agent")?;
        let id = format!(
            "finding.{}",
            sha(&canonical(&json!([debtor, q.id, q.attempt, q.key])))
        );
        let content = digest(&json!([q.found, q.note]));
        let key = self.key(
            p,
            "request.checked",
            Some(id),
            &json!({"debtor":debtor,"content":content}),
            None,
        )?;
        if let Some(saved) = self.replay(&key)? {
            return Ok(saved);
        }
        let intent = Intent::Checked {
            f,
            seq,
            attempt,
            previous,
            key: q.key.clone(),
            content,
        };
        self.execute(
            b,
            &key,
            &intent,
            || true,
            |now| {
                b.checked(
                    c,
                    &q.id,
                    Some(attempt as u64),
                    &q.key,
                    &q.found,
                    &q.note,
                    now,
                )
                .map(|_| Value::Null)
            },
        )
    }
}

pub(crate) fn operator(s: &State, a: &Access, method: &str, mut args: Value) -> Result<Answer> {
    let reg = s
        .registry
        .as_ref()
        .filter(|r| r.durable())
        .ok_or(Failure::Denied)?;
    let p = &a.principal;
    let scopes = s.policy.tokens.host_scopes(&a.key);
    let subject = s
        .policy
        .tokens
        .operator_subject(&a.key)
        .filter(|v| !v.is_empty() && v.len() <= 256)
        .ok_or(Failure::Denied)?;
    let role = s.policy.members.role(&p.account);
    if p.host.is_some()
        || p.history.is_some()
        || scopes.admin
        || scopes.supervise
        || !p.read
        || !matches!(role, Some(crate::Role::Owner | crate::Role::Member))
    {
        return Err(Failure::Denied);
    }
    let delegate = role == Some(crate::Role::Owner) && s.policy.members.room_owner_may_decide();
    let revision = s.policy.members.decision_revision();
    if args
        .as_object()
        .is_none_or(|o| o.values().any(Value::is_null))
    {
        return Err(Failure::Denied);
    }
    if method == "request.inspect" {
        let page: Inspect = serde_json::from_value(args).map_err(|_| Failure::Denied)?;
        return Ok(Ok(reg
            .review(&page.id, &p.account, delegate, revision)?
            .page(page)?));
    }
    let op = crate::agent::operation_id(&mut args)?;
    let key = reg.key(p, method, op, &args, Some(subject))?;
    let choice: Choice = serde_json::from_value(args).map_err(|_| Failure::Denied)?;
    let view = reg.review(&choice.id, &p.account, delegate, revision)?;
    if let Some(result) = reg.replay(&key)? {
        return Ok(result);
    }
    let mut d = view.decision;
    if d.attempt != choice.attempt
        || d.findings != choice.findings
        || d.snapshot != choice.snapshot
        || !matches!(
            d.state.as_str(),
            "open" | "accepted" | "uncertain" | "escalated"
        )
    {
        return Err(Failure::Conflict);
    }
    d.retry = method == "request.retry";
    if d.retry {
        if !matches!(d.state.as_str(), "uncertain" | "escalated") || d.task && !view.grant {
            return Err(Failure::Denied);
        }
        let (kind, hash) =
            reg.proof(&d, subject, choice.proof.as_deref().ok_or(Failure::Denied)?)?;
        if let Some(t) = reg.tracker() {
            t.access(|db| {
                let digest = sha(choice.proof.as_ref().ok_or(Failure::Denied)?.as_bytes());
                if db
                    .prepare("SELECT 1 FROM proofs WHERE room=? LIMIT 1 OFFSET 65535")?
                    .exists([&t.id])?
                {
                    return Err(Failure::RateLimited);
                }
                db.execute(
                    "INSERT OR IGNORE INTO proofs VALUES(?,?,?)",
                    params![t.id, digest, t.inc],
                )?;
                Ok(())
            })?;
        }
        d.kind = kind;
        d.proof = Some(hash);
    } else if choice.proof.is_some() {
        return Err(Failure::Denied);
    }
    let intent = Intent::Decide(d);
    // Revalidate after the prepare commit. Neither a changed proof nor a
    // lost barrier can be substituted for the proof recorded in the intent.
    let authorized = || {
        if s.check(a).is_err() || s.policy.members.decision_revision() != revision {
            return false;
        }
        if let (Intent::Decide(d), Some(reference)) = (&intent, &choice.proof) {
            return reg
                .proof(d, subject, reference)
                .is_ok_and(|(kind, hash)| kind == d.kind && d.proof.as_ref() == Some(&hash));
        }
        true
    };
    reg.execute(&s.broker, &key, &intent, authorized, |now| {
        let call = if method == "request.retry" {
            Broker::retry
        } else {
            Broker::close
        };
        call(
            &s.broker,
            &Caller::Operator,
            &choice.id,
            Some(choice.attempt as u64),
            Some(choice.findings as u64),
            now,
        )
        .map(|_| Value::Null)
    })
}
