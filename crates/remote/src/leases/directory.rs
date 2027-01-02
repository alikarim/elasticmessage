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
                em_protocol::new_id("inc_")
            } else {
                Self::read(&manifest)?.incarnation
            },
            meta: identity(&path.join("meta.db"), false)?,
            broker: identity(&path.join("em.db"), false)?,
            directory,
        };
        let d = Self {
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
