//! One active launch per private binding. Keep space for a stop and a late
//! observation even if ordinary sends fill the pending queue.
use super::*;
use em_protocol::{canonical, sha};
use rusqlite::{Connection, OptionalExtension, params};

pub(super) struct Store {
    journal: journal::Journal,
    _locks: Vec<profile::Exclusive>,
}
impl std::ops::Deref for Store {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.journal.db
    }
}
impl Store {
    pub(super) fn open(profiles: &Profiles, p: &Profile, c: &Credential) -> Result<Self> {
        let Mode::Agent { host_slot, .. } = &p.mode else {
            return Err(Error::Denied);
        };
        let (path, id) = profiles.database(p, c);
        let mut locks = Vec::new();
        for key in [
            json!(["host", p.origin, p.room, host_slot]),
            json!(["credential", c.fingerprint()]),
        ] {
            let f = journal::file(
                &path.with_file_name(format!("{}.owner", sha(&canonical(&key)))),
                true,
            )?;
            locks.push(profile::Exclusive::acquire(f)?);
        }
        let s = Self {
            journal: journal::Journal::open(path, id)?,
            _locks: locks,
        };
        s.execute_batch(include_str!("store.sql"))?;
        Ok(s)
    }

    pub(super) fn pending(&self) -> Result<Value> {
        let mut q = self.prepare(
            "SELECT json_object('launch',id,'phase',phase,'pid',pid,'epoch',epoch)
               FROM launch WHERE phase!='Ended'
             UNION ALL SELECT json_object('method',method,'id',id,'phase',phase)
               FROM mutations WHERE phase!='Recorded'
             UNION ALL SELECT json_object('action',id,'obligation',obligation,'attempt',attempt,'phase',phase)
               FROM actions WHERE phase!='Finished'
             UNION ALL SELECT json_object('append',id,'action',action,'phase',phase)
               FROM notes WHERE phase!='Recorded'",
        )?;
        let items = q
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|r| wire::parse(&r?))
            .collect::<Result<Vec<_>>>()?;
        Ok(Value::Array(items))
    }

    pub(super) fn launch(&self) -> Result<Option<Launch>> {
        type SavedLaunch = (String, String, i64, i64, String, i64, Option<String>);
        let row: Option<SavedLaunch> = self
            .query_row(
                "SELECT id,phase,pid,started,stop,epoch,fence FROM launch",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(id, phase, pid, start, stop, epoch, raw)| {
            let fence = raw.map(|s| wire::parse(&s)).transpose()?;
            if !id_ok(&id, "op_")
                || !id_ok(&stop, "op_")
                || pid <= 1
                || fence
                    .as_ref()
                    .is_some_and(|f| !valid_fence(f) || f["lease_epoch"] != epoch)
            {
                return Err(Error::Storage);
            }
            Ok(Launch {
                id,
                phase,
                pid,
                start,
                stop,
                epoch,
                fence,
            })
        })
        .transpose()
    }

    // During replacement keep the proven old fence until we have a higher
    // epoch. A crash before transmission must still require --replace.
    pub(super) fn prepare_open(&self, child: (i64, i64), p: &Value, epoch: i64) -> Result<()> {
        self.space()?;
        self.execute(
            "INSERT OR REPLACE INTO launch(slot,id,phase,pid,started,boot,payload,stop,epoch,fence)
             VALUES(1,?,'Prepared',?,?,?,?,?,?,
             (SELECT fence FROM launch WHERE phase='Stale' OR phase='Prepared'))",
            params![
                p["operation_id"].as_str(),
                child.0,
                child.1,
                em_clock::boot(),
                String::from_utf8(canonical(p)).map_err(|_| Error::Protocol)?,
                new_id("op_"),
                epoch
            ],
        )?;
        cut("open.prepared");
        Ok(())
    }
    pub(super) fn transition(&self, id: &str, from: &str, to: &str) -> Result<()> {
        if self.execute(
            "UPDATE launch SET phase=? WHERE id=? AND phase=?",
            params![to, id, from],
        )? != 1
        {
            return Err(Error::Storage);
        }
        if to == "Stopping" {
            cut("stop.transmit")
        }
        if to == "MayHaveSent" {
            cut("open.transmit")
        }
        Ok(())
    }
    pub(super) fn opened(&self, id: &str, r: &Value) -> Result<Value> {
        cut("open.reply");
        let f = json!({"session_id":r["session_id"],"lease_id":r["lease_id"],"lease_epoch":r["lease_epoch"]});
        if !valid_fence(&f) || !r["expires_at_broker_ms"].is_u64() {
            return Err(Error::Protocol);
        }
        let epoch = f["lease_epoch"].as_i64().ok_or(Error::Protocol)?;
        if self.execute(
            "UPDATE launch SET phase='Live',epoch=?1,fence=?2
             WHERE id=?3 AND phase='MayHaveSent' AND epoch<?1",
            params![epoch, f.to_string(), id],
        )? != 1
        {
            return Err(Error::Storage);
        }
        cut("open.recorded");
        Ok(f)
    }

    // Reserve at least 8 MiB of the 64 MiB database for shutdown and evidence.
    fn space(&self) -> Result<()> {
        let full: bool = self.query_row(
            "SELECT (page_count-freelist_count)*page_size>=56*1024*1024-524288
             FROM pragma_page_count,pragma_freelist_count,pragma_page_size",
            [],
            |r| r.get(0),
        )?;
        if full { Err(Error::Busy) } else { Ok(()) }
    }
    pub(super) fn prepare_call(
        &self,
        session: &str,
        m: &str,
        p: &mut Value,
        field: &str,
        prefix: &str,
    ) -> Result<(String, bool)> {
        let key = sha(&canonical(&json!([m, p])));
        let prior: Option<(String, String, String, String)> = self
            .query_row(
                "SELECT id,phase,payload,digest FROM mutations
             WHERE session=? AND method=? AND phase!='Recorded'",
                params![session, m],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let (id, uncertain) = if let Some((id, phase, old, digest)) = prior {
            if !id_ok(&id, prefix) {
                return Err(Error::Storage);
            }
            p[field] = json!(id);
            if key != digest || &wire::parse(&old)? != p {
                return Err(Error::Pending);
            }
            (id, phase == "MayHaveSent")
        } else {
            self.space()?;
            let id = new_id(prefix);
            p[field] = json!(id);
            let raw = String::from_utf8(canonical(p)).map_err(|_| Error::Protocol)?;
            wire::frame(MAX_ID, m, p.clone(), REQUEST)?;
            let full: bool = self.query_row(
                "SELECT count(*)>=256 OR coalesce(sum(length(CAST(payload AS BLOB))),0)+?>16777216
                     FROM mutations WHERE phase!='Recorded'",
                [raw.len() as i64],
                |r| r.get(0),
            )?;
            if full {
                return Err(Error::Busy);
            }
            self.execute(
                "INSERT INTO mutations(id,session,method,digest,payload,phase)
                 VALUES(?,?,?,?,?,'Prepared')",
                params![id, session, m, key, raw],
            )?;
            cut("agent.prepared");
            (id, false)
        };
        if !uncertain {
            self.execute("UPDATE mutations SET phase='MayHaveSent' WHERE id=?", [&id])?;
            cut("agent.transmit");
        }
        Ok((id, uncertain))
    }
    pub(super) fn record(&self, id: &str, outcome: &str) -> Result<()> {
        let tx = self.unchecked_transaction()?;
        let recorded = tx.execute(
            "UPDATE mutations SET phase='Recorded',outcome=?,payload=NULL
             WHERE id=? AND phase='MayHaveSent'",
            params![outcome, id],
        )?;
        if recorded != 1 {
            return Err(Error::Storage);
        }
        tx.execute("DELETE FROM mutations WHERE phase='Recorded' AND seq<=(SELECT max(seq)-4096 FROM mutations)",[])?;
        tx.commit()?;
        cut("agent.recorded");
        Ok(())
    }
    // Acceptance alone is insufficient. Bind the permission to this exact
    // attempt and session, then consume it once before handing control back.
    pub(super) fn reserve(&self, session: &str, obligation: &str, attempt: i64) -> Result<String> {
        let id = new_id("op_");
        self.space()?;
        if self.query_row(
            "SELECT count(*)>=256 FROM actions WHERE phase!='Finished'",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::Busy);
        }
        if self.execute(
            "INSERT OR IGNORE INTO actions(id,session,obligation,attempt,phase)
             VALUES(?,?,?,?,'Granted')",
            params![id, session, obligation, attempt],
        )? != 1
        {
            return Err(Error::Pending);
        }
        Ok(id)
    }
    pub(super) fn begin(&self, session: &str, id: &str) -> Result<()> {
        cut("start.before");
        if self.execute(
            "UPDATE actions SET phase='Possible' WHERE session=? AND id=? AND phase='Granted'",
            params![session, id],
        )? != 1
        {
            return Err(Error::Denied);
        }
        cut("start.after");
        Ok(())
    }
    pub(super) fn note(&self, action: &str, text: &str) -> Result<(String, Value, Option<String>)> {
        if !id_ok(action, "op_")
            || text.trim().is_empty()
            || text.contains('\0')
            || text.chars().count() > 4000
        {
            return Err(Error::Rejected);
        }
        let (sid, obligation, attempt): (String, String, i64) = self.query_row(
            "SELECT session,obligation,attempt FROM actions WHERE id=? AND phase='Possible'",
            [action],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if !id_ok(&sid, "ses_")
            || !id_ok(&obligation, "msg_")
            || !(1..=MAX_ID as i64).contains(&attempt)
        {
            return Err(Error::Storage);
        }
        let body = json!({"operation_id":action,"session_id":sid,"obligation_id":obligation,"attempt":attempt,"note":text});
        let digest = sha(&canonical(&body));
        let prior: Option<(String, Option<String>)> = self
            .query_row(
                "SELECT id,receipt FROM notes WHERE action=? AND digest=?",
                params![action, digest],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (key, receipt) = if let Some(found) = prior {
            found
        } else {
            let key = new_id("op_");
            if key == action {
                return Err(Error::Storage);
            }
            if self.execute(
                "INSERT INTO notes(id,action,digest,payload,phase)
                 SELECT ?,?,?,?,'Prepared' WHERE (SELECT count(*) FROM notes WHERE action=?)<16
                 AND NOT EXISTS(SELECT 1 FROM notes WHERE action=? AND phase!='Recorded')",
                params![key, action, digest, body.to_string(), action, action],
            )? != 1
            {
                return Err(Error::Pending);
            }
            cut("note.prepared");
            (key, None)
        };
        if !id_ok(&key, "op_")
            || key == action
            || receipt.as_ref().is_some_and(|n| !id_ok(n, "note_"))
        {
            return Err(Error::Storage);
        }
        self.execute(
            "UPDATE notes SET phase='MayHaveSent' WHERE id=? AND phase='Prepared'",
            [&key],
        )?;
        cut("note.transmit");
        Ok((key, body, receipt))
    }
}
