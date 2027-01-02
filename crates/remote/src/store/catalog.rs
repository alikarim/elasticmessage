use super::*;
use std::os::unix::fs::PermissionsExt;

#[derive(Clone)]
pub(super) struct Record {
    pub id: String,
    pub owner: String,
    pub slot: String,
    pub inc: String,
    pub state: String,
    pub version: i64,
    pub seal: Option<String>,
    pub possible: bool,
}
impl Record {
    pub fn path(&self, i: &Inner) -> PathBuf {
        i.root.join("slots").join(&self.slot)
    }
    pub fn receipt(&self) -> Receipt {
        Receipt {
            room: self.id.clone(),
            incarnation: self.inc.clone(),
            version: self.version,
            state: self.state.clone(),
            inventory: self.seal.clone(),
        }
    }
}

pub(super) fn private(path: &Path, dir: bool) -> Result<(u64, u64)> {
    let m = fs::symlink_metadata(path)?;
    if m.permissions().mode() & 0o077 != 0
        || if dir {
            !m.is_dir()
        } else {
            !m.is_file() || m.nlink() != 1
        }
    {
        return Err(Failure::Unavailable);
    }
    Ok((m.dev(), m.ino()))
}
pub(super) fn validate(root: &Path) -> Result<(u64, u64)> {
    private(root, true)?;
    private(&root.join("slots"), true)?;
    let control = root.join("control");
    private(&control, true)?;
    for name in ["catalog.db-wal", "catalog.db-shm", "catalog.db-journal"] {
        let p = control.join(name);
        if p.is_symlink() || p.try_exists()? {
            private(&p, false)?;
        }
    }
    private(&control.join("catalog.db"), false)
}

impl Inner {
    pub(super) fn open(
        root: &Path,
        mode: OpenMode,
        policy: StorePolicy,
        mut limits: Limits,
    ) -> Result<Self> {
        budget::fit(&mut limits)?;
        if policy.rooms.len() > 1024 {
            return Err(Failure::RateLimited);
        }
        let mut slots = HashMap::new();
        let mut owners = HashMap::new();
        for (id, p) in &policy.rooms {
            Room::valid(id)?;
            if p.owner.is_empty()
                || p.owner.len() > 128
                || p.tokens.len() > 4096
                || p.administrators.contains_key(&policy.metrics)
                || policy.provisioners.contains_key(&policy.metrics)
                || p.tokens.keys().any(|k| {
                    k == &policy.metrics
                        || policy.provisioners.contains_key(k)
                        || policy
                            .rooms
                            .values()
                            .any(|r| r.administrators.contains_key(k))
                })
            {
                return Err(Failure::Denied);
            }
            slots.insert(id.clone(), Arc::new(Slot::default()));
            owners
                .entry(p.owner.clone())
                .or_insert_with(|| Arc::new(Semaphore::new(limits.per_owner)));
        }
        let control = root.join("control");
        let path = control.join("catalog.db");
        if mode == OpenMode::CreateNew {
            fs::DirBuilder::new().mode(0o700).create(root)?;
        }
        private(root, true)?;
        let lock = File::open(root)?;
        lock.try_lock().map_err(|_| Failure::Unavailable)?;
        if mode == OpenMode::CreateNew {
            for path in [&control, &root.join("slots")] {
                fs::DirBuilder::new().mode(0o700).create(path)?;
            }
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)?
                .sync_all()?;
        }
        let identity = validate(root)?;
        let mut db = Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::ZERO)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;")?;
        if mode == OpenMode::CreateNew {
            let tx = db.transaction()?;
            tx.execute_batch(include_str!("catalog.sql"))?;
            tx.commit()?;
            File::open(control)?.sync_all()?;
            lock.sync_all()?;
            File::open(root.canonicalize()?.parent().ok_or(Failure::Unavailable)?)?.sync_all()?;
        }
        if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 1 {
            let tx = db.transaction()?;
            tx.execute_batch(include_str!("recovery.sql"))?;
            tx.commit()?;
        }
        if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? != 2
            || db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok"
            || db.prepare("PRAGMA foreign_key_check")?.exists([])?
        {
            return Err(Failure::Unavailable);
        }
        Ok(Self {
            root: root.to_owned(),
            slots,
            catalog: Arc::new(Mutex::new(db)),
            recovery: None,
            identity,
            policy,
            limits,
            healthy: Arc::new(AtomicBool::new(true)),
            sockets: Arc::new(Semaphore::new(limits.sockets)),
            loads: Arc::new(Semaphore::new(2)),
            controls: Arc::new(Semaphore::new(16)),
            workers: Arc::new(Semaphore::new(limits.workers)),
            owners,
            maintenance: Arc::new(Semaphore::new(2)),
            budget: Budget::default(),
            stats: Telemetry::default(),
            full: AtomicBool::default(),
            _lock: lock,
        })
    }
    pub(super) fn db<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut db = self.catalog.lock().map_err(|_| Failure::Unavailable)?;
        if !self.healthy.load(Ordering::Acquire) || validate(&self.root).ok() != Some(self.identity)
        {
            self.hold();
            return Err(Failure::Unavailable);
        }
        let result = f(&mut db);
        if matches!(result, Err(Failure::Unavailable)) {
            self.hold();
        }
        result
    }
    fn hold(&self) {
        if self.healthy.swap(false, Ordering::AcqRel) {
            for slot in self.slots.values() {
                slot.held.store(true, Ordering::Release);
                slot.cancel.send_replace(());
            }
        }
    }
    pub(super) fn slot(&self, id: &str) -> Result<Arc<Slot>> {
        Room::valid(id)?;
        self.slots.get(id).cloned().ok_or(Failure::Denied)
    }
    pub(super) fn record(&self, id: &str) -> Result<Option<Record>> {
        self.db(|db| {
            let record=db.query_row(
                "SELECT owner,slot,incarnation,state,version,seal,possible_live FROM rooms WHERE id=?",
                [id],
                |r| Ok(Record {
                    id:id.into(),owner:r.get(0)?,slot:r.get(1)?,inc:r.get(2)?,state:r.get(3)?,
                    version:r.get(4)?,seal:r.get(5)?,possible:r.get(6)?,
                })
            ).optional()?;
            Ok(record)
        })
    }
    pub(super) fn authorize(&self, id: &str, key: &Credential) -> Result<String> {
        let p = self.policy.rooms.get(id).ok_or(Failure::Denied)?;
        let a = p
            .resolve(key)
            .filter(|a| {
                a.expires > em_clock::wall()
                    && !a.account.is_empty()
                    && p.members.role(&a.account).is_some()
            })
            .ok_or(Failure::Denied)?;
        self.allowed(id, key, &a.account)?;
        Ok(a.account.clone())
    }
    pub(super) fn allowed(&self, id: &str, key: &Credential, account: &str) -> Result<()> {
        self.db(|db| {
            if db
                .prepare(
                    "SELECT 1 FROM revoked WHERE room=? AND
            ((kind='member' AND target=?) OR (kind='token' AND target=?))",
                )?
                .exists(params![id, account, key.0])?
            {
                Err(Failure::Denied)
            } else {
                Ok(())
            }
        })
    }
    pub(super) fn policy_for(&self, r: &Record) -> Result<RoomPolicy> {
        let mut p = self
            .policy
            .rooms
            .get(&r.id)
            .filter(|p| p.owner == r.owner)
            .ok_or(Failure::Unavailable)?
            .clone();
        self.db(|db| {
            let mut q = db.prepare("SELECT kind,target FROM revoked WHERE room=?")?;
            let mut rows = q.query([&r.id])?;
            while let Some(row) = rows.next()? {
                let target: String = row.get(1)?;
                match row.get::<_, String>(0)?.as_str() {
                    "member" => p.members.revoke(&target),
                    "token" => p.revoke(&Credential(target)),
                    _ => return Err(Failure::Unavailable),
                }
            }
            Ok(())
        })?;
        Ok(p)
    }
}
