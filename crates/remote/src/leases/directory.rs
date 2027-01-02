//! A local room has one writer. Keep the activation manifest outside the
//! directory so copying back a snapshot cannot silently opt into normal resume.
use super::*;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    /// Create a private directory and a sibling manifest. Both must be new.
    CreateNew,
    /// Require the original pair, lock and incarnation.
    Resume,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    room: String,
    incarnation: String,
    meta: (u64, u64),
    broker: (u64, u64),
    directory: (u64, u64),
}

pub(crate) struct Directory {
    pub path: PathBuf,
    pub creating: bool,
    pub managed: bool,
    pub health: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub tracker: Option<crate::store::Tracker>,
    pub ticket: Option<crate::room::Ticket>,
    manifest: PathBuf,
    expected: Manifest,
    _lock: File,
    pub evidence: Box<dyn EvidencePolicy>,
}

impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Failure::Unavailable
    }
}
fn identity(path: &Path, directory: bool) -> Result<(u64, u64)> {
    let m = fs::symlink_metadata(path)?;
    if (directory && !m.is_dir()) || (!directory && (!m.is_file() || m.nlink() != 1)) {
        return Err(Failure::Unavailable);
    }
    Ok((m.dev(), m.ino()))
}

impl Directory {
    pub fn acquire(
        room: &str,
        path: &Path,
        mode: OpenMode,
        evidence: Box<dyn EvidencePolicy>,
    ) -> Result<Self> {
        Self::open(room, path, mode, evidence, None, None)
    }
    pub(crate) fn open(
        room: &str,
        path: &Path,
        mode: OpenMode,
        evidence: Box<dyn EvidencePolicy>,
        inc: Option<&str>,
        ticket: Option<crate::room::Ticket>,
    ) -> Result<Self> {
        if ticket
            .as_ref()
            .is_some_and(|t| Some(t.incarnation.as_str()) != inc)
        {
            return Err(Failure::Unavailable);
        }
        let name = path.file_name().ok_or(Failure::Unavailable)?;
        let mut ext = name.to_os_string();
        ext.push(".activation");
        let manifest = path.with_file_name(ext);
        let creating = mode == OpenMode::CreateNew;
        if creating {
            if manifest.try_exists()? {
                return Err(Failure::Unavailable);
            }
            fs::DirBuilder::new().mode(0o700).create(path)?;
        }
        let directory = identity(path, true)?;
        let lock = File::open(path)?;
        lock.try_lock().map_err(|_| Failure::Unavailable)?;
        if creating {
            for file in ["meta.db", "em.db"] {
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(path.join(file))?
                    .sync_all()?;
            }
            lock.sync_all()?;
        }
        let expected = Manifest {
            room: room.into(),
            incarnation: if creating {
                inc.map(str::to_owned)
                    .unwrap_or_else(|| em_protocol::new_id("inc_"))
            } else {
                Self::read(&manifest)?.incarnation
            },
            meta: identity(&path.join("meta.db"), false)?,
            broker: identity(&path.join("em.db"), false)?,
            directory,
        };
        if inc.is_some_and(|i| i != expected.incarnation) {
            return Err(Failure::Unavailable);
        }
        let d = Self {
            managed: inc.is_some(),
            health: None,
            tracker: None,
            ticket,
            path: path.into(),
            creating,
            manifest,
            expected,
            _lock: lock,
            evidence,
        };
        d.validate()?;
        if !creating {
            let db = Connection::open_with_flags(
                path.join("meta.db"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?
                != if d.managed { 3 } else { 2 }
            {
                return Err(Failure::Unavailable);
            }
            d.check_activation(&db)?;
            let facts = Facts::open(&path.join("em.db"))?;
            facts.integrity()?;
        }
        Ok(d)
    }
    fn read(path: &Path) -> Result<Manifest> {
        identity(path, false)?;
        let mut bytes = Vec::new();
        File::open(path)?.take(4097).read_to_end(&mut bytes)?;
        if bytes.len() > 4096 {
            return Err(Failure::Unavailable);
        }
        serde_json::from_slice(&bytes).map_err(|_| Failure::Unavailable)
    }
    pub fn incarnation(&self) -> &str {
        &self.expected.incarnation
    }
    pub fn validate(&self) -> Result<()> {
        // Never modify a mismatched pair, even to mark it unavailable.
        if self.path.join("restore_hold").try_exists()?
            || self.expected.directory != identity(&self.path, true)?
            || self.expected.meta != identity(&self.path.join("meta.db"), false)?
            || self.expected.broker != identity(&self.path.join("em.db"), false)?
            || (!self.creating && Self::read(&self.manifest)? != self.expected)
        {
            return Err(Failure::Unavailable);
        }
        for db in ["em.db", "meta.db"] {
            for suffix in ["-wal", "-shm", "-journal"] {
                let side = self.path.join(format!("{db}{suffix}"));
                if side.is_symlink() || side.try_exists()? && identity(&side, false).is_err() {
                    return Err(Failure::Unavailable);
                }
            }
        }
        Ok(())
    }
    pub fn check_activation(&self, db: &Connection) -> Result<()> {
        if !db
            .prepare(
                "SELECT 1 FROM activation WHERE room_id=? AND incarnation=? AND phase IN
                 ('active','recovering')",
            )?
            .exists(params![self.expected.room, self.incarnation()])?
        {
            return Err(Failure::Unavailable);
        }
        Ok(())
    }
    pub fn publish(&mut self) -> Result<()> {
        self.validate()?;
        if self.creating {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&self.manifest)?;
            file.write_all(&serde_json::to_vec(&self.expected).map_err(|_| Failure::Unavailable)?)?;
            file.sync_all()?;
            self._lock.sync_all()?;
            File::open(
                self.path
                    .canonicalize()?
                    .parent()
                    .ok_or(Failure::Unavailable)?,
            )?
            .sync_all()?;
            self.creating = false;
        }
        self.validate()
    }
}

// Stopped v2 adoption is a local administrative action. Copy while owning
// the source lock, then fence that source before publishing the catalog row.
impl Directory {
    pub fn preflight(room: &str, source: &Path) -> Result<Self> {
        let old = Self::acquire(room, source, OpenMode::Resume, Box::new(crate::DenyAll))?;
        let db = Connection::open(source.join("meta.db"))?;
        lifecycle::integrity(&db)?;
        let busy = db.prepare(
            "SELECT 1 FROM leases WHERE state IN ('online','disconnected')
             UNION ALL SELECT 1 FROM operations WHERE state NOT IN ('Confirmed','Aborted')
             UNION ALL SELECT 1 FROM expiry_targets UNION ALL SELECT 1 FROM activation WHERE phase<>'active'"
        )?.exists([])?;
        if busy {
            return Err(Failure::Conflict);
        }
        Ok(old)
    }
    pub fn import(room: &str, source: &Path, target: &Path, inc: &str) -> Result<()> {
        let marker = source.join("restore_hold");
        if marker.try_exists()? {
            identity(&marker, false)?;
            if fs::read(&marker)? != inc.as_bytes() {
                return Err(Failure::Unavailable);
            }
            return Ok(());
        }
        let old = Self::preflight(room, source)?;
        let mut next = Self::open(
            room,
            target,
            OpenMode::CreateNew,
            Box::new(crate::DenyAll),
            Some(inc),
            None,
        )?;
        for name in ["meta.db", "em.db"] {
            let conn = Connection::open(source.join(name))?;
            conn.execute(
                "VACUUM INTO ?",
                [target.join(name).to_str().ok_or(Failure::Unavailable)?],
            )?;
        }
        let mut meta = Connection::open(target.join("meta.db"))?;
        let tx = meta.transaction()?;
        tx.execute_batch(include_str!("managed.sql"))?;
        tx.execute("UPDATE activation SET incarnation=?", [inc])?;
        tx.commit()?;
        drop(meta);
        next.publish()?;
        old.validate()?;
        let mut hold = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(marker)?;
        hold.write_all(inc.as_bytes())?;
        hold.sync_all()?;
        old._lock.sync_all()?;
        Ok(())
    }
}
