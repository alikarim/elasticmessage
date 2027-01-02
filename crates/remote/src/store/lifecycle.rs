use super::*;
use std::io::Read;

struct Action {
    op: String,
    method: String,
    target: Option<String>,
}
fn cut(_name: &str, _version: i64) {
    #[cfg(test)]
    if std::env::var("EM_STORE_STEP")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        == Some(_version)
        && std::env::var_os("EM_STORE_CHILD").is_some()
        && std::env::var("EM_STORE_CUT").as_deref() == Ok(_name)
    {
        std::process::exit(87);
    }
}
fn is_create(m: &str) -> bool {
    matches!(m, "create" | "import")
}

impl Inner {
    pub(super) fn transition(
        &self,
        key: &Credential,
        id: &str,
        op: &str,
        version: i64,
        method: &str,
        target: Option<&str>,
    ) -> Result<Receipt> {
        let slot = self.slot(id)?;
        let policy = &self.policy.rooms[id];
        let actor = if is_create(method) {
            self.policy
                .provisioners
                .get(key)
                .filter(|a| *a == &policy.owner)
        } else {
            policy.administrators.get(key)
        }
        .ok_or(Failure::Denied)?;
        self.allowed(id, key, actor)?;
        if !em_protocol::id_ok(op, "op_")
            || version < 0
            || target.is_some_and(|t| t.is_empty() || t.len() > 4096 || t.contains('\0'))
            || matches!(method, "member" | "token" | "delete" | "import") != target.is_some()
        {
            return Err(Failure::Denied);
        }
        let mut local = slot.local.lock().unwrap();
        self.allowed(id, key, actor)?;
        let digest = sha(&em_protocol::canonical(&json!([
            id, version, method, target
        ])));
        let existing = self.db(|db| {
            Ok(db
                .query_row(
                    "SELECT actor,digest,outcome FROM actions WHERE room=? AND operation=?",
                    params![id, op],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()?)
        })?;
        if let Some((who, prior, result)) = existing {
            if who != *actor {
                return Err(Failure::Denied);
            }
            if prior != digest {
                return Err(Failure::Conflict);
            }
            if let Some(result) = result {
                if result == "conflict" {
                    return Err(Failure::Conflict);
                }
                let old: Receipt =
                    serde_json::from_str(&result).map_err(|_| Failure::Unavailable)?;
                if self.record(id)?.is_none_or(|r| r.inc != old.incarnation) {
                    return Err(Failure::Conflict);
                }
                return Ok(old);
            }
            return Err(Failure::Unavailable);
        }
        if slot.held.load(Ordering::Acquire) {
            return Err(Failure::Unavailable);
        }
        let r = self.record(id)?;
        match &r {
            None if is_create(method) && version == 0 => {}
            Some(r)
                if r.version == version
                    && match method {
                        "suspend" => r.state == "active",
                        "resume" | "archive" => r.state == "suspended",
                        "reopen" => r.state == "archived",
                        "delete" => r.state == "archived" && r.seal.as_deref() == target,
                        "member" | "token" => r.state != "deleted",
                        _ => false,
                    } => {}
            _ => return Err(Failure::Conflict),
        }
        if matches!(method, "member" | "token") {
            let v = target.ok_or(Failure::Denied)?;
            let known = if method == "member" {
                policy.members.role(v).is_some() || policy.administrators.values().any(|a| a == v)
            } else {
                let cred = Credential(v.into());
                policy.tokens.contains_key(&cred) || policy.administrators.contains_key(&cred)
            };
            if !known {
                return Err(Failure::Denied);
            }
            self.db(|db| {
                if db
                    .prepare("SELECT 1 FROM revoked WHERE room=? AND kind=? AND target=?")?
                    .exists(params![id, method, v])?
                {
                    return Err(Failure::Conflict);
                }
                Ok(())
            })?;
        }
        if let Some(current) = &r {
            self.check_restore_gate(current, method)?;
        }
        if method == "import" {
            Directory::preflight(id, Path::new(target.ok_or(Failure::Denied)?))?;
        }
        let critical = matches!(method, "suspend" | "member" | "token");
        if !critical && !matches!(method, "delete" | "archive") && self.full.load(Ordering::Acquire)
        {
            return Err(Failure::RateLimited);
        }
        let _maint = if critical && local.worker.is_some() || matches!(method, "member" | "token") {
            None
        } else {
            Some(take(&self.maintenance)?)
        };
        let blocked = local.worker.as_ref().map(|w| w.room.clone());
        if let Some(w) = &blocked {
            w.block();
        }
        slot.held.store(true, Ordering::Release);
        slot.cancel.send_replace(());
        let prepared = self.db(|db| {
            let tx = db.transaction()?;
            if !critical {
                let mut events = tx.prepare("SELECT 1 FROM events LIMIT 1 OFFSET 61439")?;
                let mut actions =
                    tx.prepare("SELECT 1 FROM actions WHERE room=? LIMIT 1 OFFSET 65535")?;
                if events.exists([])? || actions.exists([id])? {
                    return Err(Failure::RateLimited);
                }
            }
            if is_create(method) {
                let mut rooms = tx.prepare("SELECT 1 FROM rooms LIMIT 1 OFFSET 1023")?;
                let mut owned =
                    tx.prepare("SELECT 1 FROM rooms WHERE owner=? LIMIT 1 OFFSET 63")?;
                if rooms.exists([])? || owned.exists([actor])? {
                    return Err(Failure::RateLimited);
                }
                let slot = new_id("rm").to_ascii_lowercase();
                tx.execute(
                    "INSERT INTO rooms(id,owner,slot,incarnation,state)
                     VALUES (?,?,?,?,'creating')",
                    params![id, actor, slot, new_id("inc_")],
                )?;
            }
            tx.execute(
                "INSERT INTO actions VALUES(?,?,?,?,?,?,?,NULL)",
                params![id, op, actor, digest, method, version, target],
            )?;
            if matches!(method, "member" | "token") {
                tx.execute(
                    "INSERT OR IGNORE INTO revoked VALUES(?,?,?)",
                    params![id, method, target],
                )?;
                tx.execute("UPDATE rooms SET policy=policy+1 WHERE id=?", [id])?;
            }
            cut("pre_intent", version);
            tx.commit()?;
            Ok(())
        });
        if let Err(e) = prepared {
            if e == Failure::RateLimited {
                if let Some(w) = blocked {
                    w.unblock();
                }
                slot.held.store(false, Ordering::Release);
            }
            return Err(e);
        }
        cut("intent", version);
        let record = self.record(id)?.ok_or(Failure::Unavailable)?;
        let action = Action {
            op: op.into(),
            method: method.into(),
            target: target.map(str::to_owned),
        };
        let result = self.apply(&record, &mut local, &action);
        if result.is_ok() || result == Err(Failure::Conflict) {
            if method != "suspend"
                && let Some(w) = blocked
            {
                w.unblock();
            }
            slot.held.store(false, Ordering::Release);
        }
        result
    }

    pub(super) fn resume_action(&self, r: &Record, local: &mut Resident) -> Result<()> {
        let pending = self.db(|db| {
            Ok(db
                .query_row(
                    "SELECT operation,method,target FROM actions WHERE room=? AND outcome IS NULL",
                    [&r.id],
                    |row| {
                        Ok(Action {
                            op: row.get(0)?,
                            method: row.get(1)?,
                            target: row.get(2)?,
                        })
                    },
                )
                .optional()?)
        })?;
        if let Some(a) = pending {
            match self.apply(r, local, &a) {
                Ok(_) | Err(Failure::Conflict) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
    fn apply(&self, previous: &Record, local: &mut Resident, a: &Action) -> Result<Receipt> {
        let mut r = previous.clone();
        let path = r.path(self);
        let mut rejected = false;
        let method = &*a.method;
        let target = a.target.as_deref().unwrap_or_default();
        let state = match method {
            "create" | "import" => {
                // An unpublished slot has no client activity. Rebuild incomplete
                // creations from the reserved identity under closed admission.
                if method == "create" || !Path::new(target).join("restore_hold").try_exists()? {
                    self.reclaim(&r)?;
                }
                cut("pre_files", previous.version);
                if method == "import" {
                    match Directory::import(&r.id, Path::new(target), &path, &r.inc) {
                        Ok(()) => {}
                        Err(Failure::Conflict) => {
                            self.db(|db| {
                                let tx = db.transaction()?;
                                tx.execute(
                                    "DELETE FROM actions WHERE room=? AND operation=?",
                                    params![r.id, a.op],
                                )?;
                                tx.execute(
                                    "DELETE FROM rooms WHERE id=? AND state='creating'",
                                    [&r.id],
                                )?;
                                tx.commit()?;
                                Ok(())
                            })?;
                            return Err(Failure::Conflict);
                        }
                        Err(e) => return Err(e),
                    }
                }
                let mode = if method == "create" {
                    OpenMode::CreateNew
                } else {
                    OpenMode::Resume
                };
                self.launch(&r, mode, None)?.join()?;
                cut("files", previous.version);
                local.due = Some(Instant::now() + Duration::from_secs(60));
                "active"
            }
            "suspend" | "resume" | "archive" => {
                let worker = local.worker.take();
                let room = match &worker {
                    Some(w) => w.room.clone(),
                    None => self.launch(&r, OpenMode::Resume, local.ticket.take())?,
                };
                let work: Result<()> = (|| {
                    if method == "suspend" {
                        room.suspend()?;
                        cut("evicted", previous.version);
                    }
                    self.collect(&r.id, &room, true)?;
                    if method == "archive" {
                        rejected = !room.barrier(|s| {
                            s.registry
                                .as_ref()
                                .ok_or(Failure::Unavailable)?
                                .can_archive()
                        })?;
                    }
                    Ok(())
                })();
                room.join()?;
                work?;
                local.due = None;
                match method {
                    "resume" => {
                        r.seal = None;
                        local.due = Some(Instant::now() + Duration::from_secs(60));
                        "active"
                    }
                    "archive" if !rejected => {
                        r.seal = Some(seal(&path, true)?);
                        cut("sealed", previous.version);
                        "archived"
                    }
                    _ => "suspended",
                }
            }
            "reopen" | "delete" => {
                if Some(seal(&path, false)?) != r.seal {
                    return Err(Failure::Unavailable);
                }
                if method == "delete" {
                    "deleted"
                } else {
                    r.seal = None;
                    "suspended"
                }
            }
            "member" | "token" => {
                if let Some(worker) = &local.worker {
                    let member = method == "member";
                    let who = target.to_owned();
                    worker.room.barrier(move |s| {
                        if member {
                            s.policy.members.revoke(&who);
                        } else {
                            s.policy.tokens.revoke(&Credential(who));
                        }
                        s.invalidate();
                        Ok(())
                    })?;
                }
                &previous.state
            }
            _ => return Err(Failure::Unavailable),
        };
        if !rejected {
            r.version += 1;
            r.state = state.into();
            if !matches!(method, "member" | "token") {
                r.possible = false;
            }
        }
        let receipt = r.receipt();
        let answer = if rejected {
            "conflict".into()
        } else {
            serde_json::to_string(&receipt).map_err(|_| Failure::Unavailable)?
        };
        self.db(|db| {
            let tx = db.transaction()?;
            let room = tx.execute(
                "UPDATE rooms SET version=?,state=?,seal=?,possible_live=?
                 WHERE id=? AND version=?",
                params![
                    r.version,
                    r.state,
                    r.seal,
                    r.possible,
                    r.id,
                    previous.version
                ],
            )?;
            let action = tx.execute(
                "UPDATE actions SET outcome=? WHERE room=? AND operation=? AND outcome IS NULL",
                params![answer, r.id, a.op],
            )?;
            if room != 1 || action != 1 {
                return Err(Failure::Unavailable);
            }
            let event = if rejected { "busy" } else { method };
            audit::event(&tx, event, Some(&r), em_clock::wall().as_secs() as i64, 1)?;
            cut("pre_commit", previous.version);
            tx.commit()?;
            Ok(())
        })?;
        cut("committed", previous.version);
        if method == "delete" {
            self.reclaim(&r)?;
        }
        if rejected {
            Err(Failure::Conflict)
        } else {
            Ok(receipt)
        }
    }
    pub(super) fn reclaim(&self, r: &Record) -> Result<()> {
        let p = r.path(self);
        if p.is_symlink() {
            return Err(Failure::Unavailable);
        }
        if p.try_exists()? {
            catalog::private(&p, true)?;
            let lock = File::open(&p)?;
            lock.try_lock().map_err(|_| Failure::Unavailable)?;
            // Reclaim only files owned by the slot. Unexpected inventories
            // stay held for the operator, including after a committed delete.
            let mut files = Vec::new();
            for item in fs::read_dir(&p)? {
                let item = item?;
                let path = item.path();
                let name = item.file_name();
                let known = name == "restore_hold"
                    || ["meta.db", "em.db"].iter().any(|db| {
                        ["", "-shm", "-wal", "-journal"]
                            .iter()
                            .any(|suffix| name == std::ffi::OsStr::new(&format!("{db}{suffix}")))
                    });
                if !known {
                    return Err(Failure::Unavailable);
                }
                catalog::private(&path, false)?;
                files.push(path);
            }
            for file in files {
                fs::remove_file(file)?;
            }
            fs::remove_dir(&p)?;
        }
        let manifest = p.with_extension("activation");
        if manifest.is_symlink() {
            return Err(Failure::Unavailable);
        }
        if manifest.try_exists()? {
            catalog::private(&manifest, false)?;
            fs::remove_file(manifest)?;
        }
        File::open(self.root.join("slots"))?.sync_all()?;
        Ok(())
    }
}

pub(super) fn seal(path: &Path, checkpoint: bool) -> Result<String> {
    catalog::private(path, true)?;
    let lock = File::open(path)?;
    lock.try_lock().map_err(|_| Failure::Unavailable)?;
    if checkpoint {
        // The read-only facts connection can be the last handle to close.
        // Finish WAL checkpointing before computing the immutable seal.
        for name in ["em.db", "meta.db"] {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let p = path.join(format!("{name}{suffix}"));
                if suffix.is_empty() || p.is_symlink() || p.try_exists()? {
                    catalog::private(&p, false)?;
                }
            }
            let db = Connection::open_with_flags(
                path.join(name),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )?;
            if db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                r.get::<_, i64>(0)
            })? != 0
            {
                return Err(Failure::Unavailable);
            }
        }
        lock.sync_all()?;
    }
    if fs::read_dir(path)?.count() != 2 {
        return Err(Failure::Unavailable);
    }
    let mut chain = String::new();
    let mut buf = vec![0; 65536];
    for p in [
        path.join("meta.db"),
        path.join("em.db"),
        path.with_extension("activation"),
    ] {
        let identity = catalog::private(&p, false)?;
        let mut f = File::open(p)?;
        let len = f.metadata()?.len();
        chain = sha(format!("{chain}{identity:?}/{len}").as_bytes());
        let mut remaining = len;
        while remaining != 0 {
            let size = remaining.min(buf.len() as u64) as usize;
            f.read_exact(&mut buf[..size])?;
            chain = sha(format!("{chain}{}", sha(&buf[..size])).as_bytes());
            remaining -= size as u64;
        }
    }
    Ok(chain)
}
