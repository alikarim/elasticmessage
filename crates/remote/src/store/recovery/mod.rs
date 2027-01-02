//! Local recovery controls only. HTTP and WebSocket data credentials do
//! not grant maintenance authority. The catalog is outside both room files.
mod backup;
mod install;

use super::*;
use rusqlite::OpenFlags;

fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Failure::Unavailable)
    }
}
fn encode(v: &impl Serialize) -> Result<String> {
    serde_json::to_string(v).map_err(|_| Failure::Unavailable)
}
fn connect(path: &Path) -> Result<Connection> {
    catalog::private(path, false)?;
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::ZERO)?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;",
    )?;
    Ok(db)
}
fn integrity(db: &Connection) -> Result<()> {
    require(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 3
            && db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))? == "ok"
            && !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
    )
}
fn private_file(path: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?)
}
fn cut(_name: &str) {
    #[cfg(test)]
    if std::env::var_os("EM_RESTORE_CHILD").is_some()
        && std::env::var("EM_RESTORE_CUT").as_deref() == Ok(_name)
    {
        std::process::exit(88)
    }
}

/// A reference to examine before resume. Acknowledging it neither
/// resolves a request nor authorizes a retry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryItem {
    pub message: String,
    pub sender: String,
    pub recipient: String,
    pub reason: String,
    pub through_attempt: i64,
}

/// A restore initiated while the original pair is missing. This command
/// uses the same durable operation namespace as an online restore.
pub struct OfflineRestore {
    pub room: String,
    pub operation: String,
    pub version: i64,
    pub image: String,
}
impl LocalRoomStore {
    /// Acquire the store lock and recover the selected room before ordinary
    /// startup can touch any worker. Requires the surviving trusted catalog.
    pub fn restore_offline(
        root: &Path,
        policy: StorePolicy,
        limits: Limits,
        key: Credential,
        request: OfflineRestore,
    ) -> Result<Receipt> {
        let inner = Self::offline(root, OpenMode::Resume, policy, limits, Some(key.clone()))?;
        inner.measure()?;
        let r = inner.record(&request.room)?.ok_or(Failure::Denied)?;
        require(
            r.owner
                == inner
                    .policy
                    .rooms
                    .get(&request.room)
                    .ok_or(Failure::Denied)?
                    .owner,
        )?;
        inner.recover_image(&r)?;
        inner.maintenance_action(
            &key,
            &request.room,
            &request.operation,
            request.version,
            Some(request.image),
        )
    }
    /// The receipt's inventory is the opaque local backup ID.
    pub async fn backup(
        &self,
        key: Credential,
        room: String,
        operation: String,
        version: i64,
    ) -> Result<Receipt> {
        self.control(move |i| i.maintenance_action(&key, &room, &operation, version, None))
            .await
    }
    /// Publish a fresh suspended incarnation. Use a different administration
    /// credential for inventory review and a separate versioned Resume.
    pub async fn restore(
        &self,
        key: Credential,
        room: String,
        operation: String,
        version: i64,
        image: String,
    ) -> Result<Receipt> {
        self.control(move |i| i.maintenance_action(&key, &room, &operation, version, Some(image)))
            .await
    }
    /// Next 64 unresolved references from the selected restore.
    pub async fn recovery_items(
        &self,
        key: Credential,
        room: String,
        inc: String,
    ) -> Result<Vec<RecoveryItem>> {
        let i = self.0.clone();
        let permit = take(&i.controls)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            i.review(&key, &room, &inc, None)
        })
        .await
        .map_err(|_| Failure::Unavailable)?
    }
    /// Attest that the exact page returned above was reconciled offline.
    /// A stale or partial page cannot consume a later one.
    pub async fn acknowledge_recovery(
        &self,
        key: Credential,
        room: String,
        inc: String,
        items: Vec<RecoveryItem>,
    ) -> Result<()> {
        let i = self.0.clone();
        let permit = take(&i.controls)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            i.review(&key, &room, &inc, Some(items)).map(drop)
        })
        .await
        .map_err(|_| Failure::Unavailable)?
    }
}
impl Inner {
    fn review(
        &self,
        key: &Credential,
        id: &str,
        inc: &str,
        ack: Option<Vec<RecoveryItem>>,
    ) -> Result<Vec<RecoveryItem>> {
        let slot = self.slot(id)?;
        let _guard = slot.local.lock().unwrap();
        let account = self.policy.rooms[id]
            .administrators
            .get(key)
            .ok_or(Failure::Denied)?;
        self.allowed(id, key, account)?;
        let r = self.record(id)?.ok_or(Failure::Denied)?;
        if r.inc != inc || r.state != "suspended" || slot.held.load(Ordering::Acquire) {
            return Err(Failure::Conflict);
        }
        self.db(|db|{
            let tx=db.transaction()?;
            let (generation,start):(i64,i64)=tx.query_row("SELECT generation,reviewed FROM restores WHERE room=? AND inc=? AND phase='published'",
                params![id,inc],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or(Failure::Conflict)?;
            let page=tx.prepare("SELECT message,sender,recipient,reason,attempt FROM inventory WHERE room=? AND generation=?
                ORDER BY message,recipient,reason LIMIT 64 OFFSET ?")?.query_map(params![id,generation,start],|r|Ok(RecoveryItem{
                message:r.get(0)?,sender:r.get(1)?,recipient:r.get(2)?,reason:r.get(3)?,through_attempt:r.get(4)?
            }))?.collect::<rusqlite::Result<Vec<_>>>()?;
            if let Some(ack)=ack {
                if page.is_empty() || ack!=page {return Err(Failure::Conflict)}
                tx.execute("UPDATE restores SET reviewed=reviewed+? WHERE inc=?",params![page.len() as i64,inc])?;
                audit::event(&tx,"reviewed",Some(&r),em_clock::wall().as_secs() as i64,page.len() as i64)?;
            }
            tx.commit()?;
            Ok(page)
        })
    }

    fn maintenance_action(
        &self,
        key: &Credential,
        id: &str,
        op: &str,
        version: i64,
        image: Option<String>,
    ) -> Result<Receipt> {
        if self.recovery.as_ref() != Some(key)
            || !em_protocol::id_ok(op, "op_")
            || image
                .as_ref()
                .is_some_and(|s| !em_protocol::id_ok(s, "cut_"))
        {
            return Err(Failure::Denied);
        }
        let slot = self.slot(id)?;
        let mut local = slot.local.lock().unwrap();
        let r = self.record(id)?.ok_or(Failure::Denied)?;
        let actor = format!("recovery/{}", key.0);
        let digest = sha(&em_protocol::canonical(&json!([
            "recovery", id, version, image
        ])));
        let existing = self.db(|db| {
            Ok(db
                .query_row(
                    "SELECT actor,digest,outcome FROM actions WHERE room=? AND operation=?",
                    params![id, op],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()?)
        })?;
        if let Some((who, d, old)) = existing {
            if who != actor {
                return Err(Failure::Denied);
            }
            if d != digest {
                return Err(Failure::Conflict);
            }
            return serde_json::from_str(&old.ok_or(Failure::Unavailable)?)
                .map_err(|_| Failure::Unavailable);
        }
        if slot.held.load(Ordering::Acquire) {
            return Err(Failure::Unavailable);
        }
        if r.version != version
            || !(r.state == "active" || image.is_some() && r.state == "suspended")
        {
            return Err(Failure::Conflict);
        }
        let _permit = take(&self.maintenance)?;
        if self.full.load(Ordering::Acquire) {
            return Err(Failure::RateLimited);
        }
        self.db(|db| {
            let (table, cap) = if let Some(cut) = &image {
                if !db
                    .prepare("SELECT 1 FROM images WHERE room=? AND cut=?")?
                    .exists(params![id, cut])?
                {
                    return Err(Failure::Denied);
                }
                tracker::verify(db, id)?;
                ("restores", 16)
            } else {
                ("images", 4)
            };
            if db
                .prepare(&format!(
                    "SELECT 1 FROM {table} WHERE room=? LIMIT 1 OFFSET ?"
                ))?
                .exists(params![id, cap - 1])?
                || db
                    .prepare("SELECT 1 FROM events LIMIT 1 OFFSET 61439")?
                    .exists([])?
            {
                return Err(Failure::RateLimited);
            }
            Ok(())
        })?;
        let Some(image) = image else {
            return self.capture(&r, &mut local, op.into(), digest, actor);
        };
        slot.held.store(true, Ordering::Release);
        slot.cancel.send_replace(());
        if let Some(worker) = local.worker.take() {
            worker.room.block();
            self.collect(id, &worker.room, true)?;
            worker.room.join()?;
        }
        *local = Resident::default();
        cut("before_hold");
        self.db(|db|{
            let tx=db.transaction()?;
            let target=new_id("rm").to_ascii_lowercase();
            require(!self.root.join("slots").join(&target).try_exists()? &&
                !tx.prepare("SELECT 1 FROM rooms WHERE slot=?1 UNION ALL SELECT 1 FROM restores WHERE old_slot=?1")?.exists([&target])?)?;
            tx.execute("INSERT INTO actions VALUES(?,?,?,?,'restore',?,?,NULL)",params![id,op,actor,digest,version,image])?;
            tx.execute("INSERT INTO restores(room,op,cut,generation,old_slot,slot,inc,phase)
                SELECT ?1,?2,?3,COALESCE(MAX(generation),0)+1,?4,?5,?6,'held' FROM restores WHERE room=?1",
                params![id,op,image,r.slot,target,new_id("inc_")])?;
            tx.execute("INSERT OR IGNORE INTO revoked SELECT room,'token',token FROM issued WHERE room=?",[id])?;
            tx.commit()?;
            Ok(())
        })?;
        cut("held");
        let receipt = self.install(&r)?;
        slot.held.store(false, Ordering::Release);
        Ok(receipt)
    }

    pub(super) fn recover_image(&self, r: &Record) -> Result<()> {
        self.discard_unpublished(&r.id)?;
        let pending = self.db(|db| {
            Ok(db
                .prepare("SELECT 1 FROM restores WHERE room=? AND phase<>'published'")?
                .exists([&r.id])?)
        })?;
        if pending {
            self.install(r)?;
        } else if r.state == "suspended" {
            let resuming=self.db(|db|Ok(db.prepare("SELECT 1 FROM actions WHERE room=? AND method='resume' AND outcome IS NULL")?.exists([&r.id])?))?;
            if !resuming {
                self.validate_selection(r)?;
            }
        }
        Ok(())
    }
    fn validate_selection(&self, r: &Record) -> Result<()> {
        self.db(|db| {
            tracker::verify_selection(db, &r.id)?;
            if let Some(seal) = &r.seal {
                require(
                    db.prepare(
                        "SELECT 1 FROM restores WHERE inc=? AND seal=? AND phase='published'",
                    )?
                    .exists(params![r.inc, seal])?,
                )?;
            }
            Ok(())
        })?;
        if let Some(seal) = &r.seal {
            require(lifecycle::seal(&r.path(self), false)? == *seal)?;
            install::verify(&r.path(self), &r.id, &r.inc)?;
        }
        Ok(())
    }
    pub(super) fn check_restore_gate(&self, r: &Record, method: &str) -> Result<()> {
        if r.state == "suspended" && matches!(method, "resume" | "archive") {
            self.validate_selection(r)?;
            self.db(|db| {
                if db
                    .prepare("SELECT 1 FROM restores WHERE inc=? AND reviewed<>items")?
                    .exists([&r.inc])?
                {
                    return Err(Failure::Conflict);
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
