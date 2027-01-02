//! Persist only history drafts and small receipts. A transport correlation ID
//! lives for one call, while the supplied msg_ ID survives every retry.
use super::*;
use em_protocol::{canonical, id_ok, name_ok, new_id, sha};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    fs::{File, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(super) struct Journal {
    pub(super) db: Connection,
    _lock: profile::Exclusive,
}
const MAX_PENDING: i64 = 256;
const MAX_BYTES: i64 = 16 * 1024 * 1024;
pub(super) fn file(path: &Path, create: bool) -> Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    profile::check_file(&f)?;
    Ok(f)
}
impl Journal {
    pub(super) fn open(path: PathBuf, binding: String) -> Result<Self> {
        let lock = profile::Exclusive::acquire(file(&path.with_extension("lock"), true)?)?;
        for suffix in ["sqlite-wal", "sqlite-shm", "sqlite-journal"] {
            let p = path.with_extension(suffix);
            match p.symlink_metadata() {
                Ok(_) => {
                    file(&p, false)?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err(Error::Storage),
            }
        }
        // The lock outlives the database connection. Once initialized, loss
        // or truncation of the ledger must not reopen admission as a new user.
        let initialized = lock.metadata()?.len() != 0;
        let f = file(&path, !initialized)?;
        let fresh = f.metadata()?.len() == 0;
        if initialized && fresh {
            return Err(Error::Storage);
        }
        let db = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_millis(200))?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA journal_mode=WAL;
     PRAGMA wal_autocheckpoint=256; PRAGMA journal_size_limit=4194304; PRAGMA max_page_count=16384;")?;
        if fresh {
            db.execute_batch(
                "BEGIN IMMEDIATE;
      CREATE TABLE binding(id TEXT PRIMARY KEY) STRICT;
      CREATE TABLE intents(seq INTEGER PRIMARY KEY, id TEXT UNIQUE NOT NULL,
       phase TEXT NOT NULL CHECK(phase IN ('Prepared','MayHaveSent','Recorded')),
       draft BLOB, digest TEXT NOT NULL, outcome TEXT,
       CHECK ((phase='Recorded' AND draft IS NULL AND outcome IS NOT NULL) OR
              (phase!='Recorded' AND draft IS NOT NULL AND outcome IS NULL))) STRICT;
      PRAGMA user_version=1;",
            )?;
            db.execute("INSERT INTO binding VALUES(?)", [&binding])?;
            db.execute_batch("COMMIT")?;
            File::open(path.parent().ok_or(Error::Storage)?)?.sync_all()?;
        }
        let valid = db.query_row(
            "SELECT id=? AND (SELECT user_version FROM pragma_user_version)=1 FROM binding",
            [binding],
            |r| r.get::<_, bool>(0),
        )?;
        if !valid || db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok" {
            return Err(Error::Storage);
        }
        if !initialized {
            lock.set_len(1)?;
            lock.sync_all()?;
            File::open(path.parent().ok_or(Error::Storage)?)?.sync_all()?;
        }
        Ok(Self { db, _lock: lock })
    }
    fn pending(&self) -> Result<Value> {
        let mut stmt = self.db.prepare(
            "SELECT id,phase FROM intents WHERE phase!='Recorded' ORDER BY seq LIMIT 257",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(json!({"id":r.get::<_,String>(0)?,"phase":r.get::<_,String>(1)?}))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.len() > MAX_PENDING as usize {
            return Err(Error::Storage);
        }
        Ok(Value::Array(rows))
    }
    fn prepare(&mut self, d: &Value) -> Result<()> {
        let id = d["id"].as_str().ok_or(Error::Protocol)?;
        let bytes = canonical(d);
        let tx = self.db.transaction()?;
        let (n, size): (i64, i64) = tx.query_row(
            "SELECT count(*),coalesce(sum(length(draft)),0) FROM intents WHERE phase!='Recorded'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if n >= MAX_PENDING || size + bytes.len() as i64 > MAX_BYTES {
            return Err(Error::Busy);
        }
        // This CLI serializes logical sends, even across aliases and restarts.
        if n > 0 {
            return Err(Error::Pending);
        }
        tx.execute(
            "INSERT INTO intents(id,phase,draft,digest) VALUES(?,'Prepared',?,?)",
            params![id, bytes, sha(&bytes)],
        )?;
        cut("prepare.before");
        tx.commit()?;
        cut("prepare.after");
        Ok(())
    }
    fn lookup(&self, id: &str) -> Result<(String, Value)> {
        let (phase, data, digest, outcome): (String, Option<Vec<u8>>, String, Option<String>) =
            self.db
                .query_row(
                    "SELECT phase,draft,digest,outcome FROM intents WHERE id=?",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?
                .ok_or(Error::Rejected)?;
        if let Some(bytes) = data {
            let d = wire::parse(std::str::from_utf8(&bytes).map_err(|_| Error::Storage)?)?;
            if sha(&bytes) != digest
                || d["id"] != id
                || !matches!(d["kind"].as_str(), Some("ask" | "inform" | "cancel"))
            {
                return Err(Error::Storage);
            }
            Ok((phase, d))
        } else {
            Ok((phase, wire::parse(&outcome.ok_or(Error::Storage)?)?))
        }
    }
    fn mark(&mut self, id: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        if tx.execute(
            "UPDATE intents SET phase='MayHaveSent' WHERE id=? AND phase='Prepared'",
            [id],
        )? != 1
        {
            return Err(Error::Storage);
        }
        cut("send.before");
        tx.commit()?;
        cut("send.after");
        Ok(())
    }
    fn record(&mut self, id: &str, result: &Value) -> Result<()> {
        let tx = self.db.transaction()?;
        if tx.execute("UPDATE intents SET phase='Recorded',draft=NULL,outcome=? WHERE id=? AND phase='MayHaveSent'",params![result.to_string(),id])?!=1{return Err(Error::Storage)}
        tx.execute("DELETE FROM intents WHERE phase='Recorded' AND seq <= (SELECT max(seq)-4096 FROM intents)",[])?;
        cut("record.before");
        tx.commit()?;
        cut("record.after");
        Ok(())
    }
}
pub struct History<'a> {
    remote: &'a Remote,
    journal: Arc<Mutex<Journal>>,
}
impl Remote {
    pub async fn history<'a>(&'a self, profiles: &Profiles) -> Result<History<'a>> {
        if !matches!(self.profile.mode, Mode::History(_)) {
            return Err(Error::Denied);
        }
        let db = profiles.database(&self.profile, &self.credential);
        Ok(History {
            remote: self,
            journal: open(db).await?,
        })
    }
    pub async fn receipt(&self, id: &str) -> Result<Value> {
        let Mode::History(ref name) = self.profile.mode else {
            return Err(Error::Denied);
        };
        if !id_ok(id, "msg_") {
            return Err(Error::Protocol);
        }
        let v = self
            .rpc(
                "client.receipt",
                json!({"id":id,"scope":{"name":name,"project":self.profile.room}}),
            )
            .await?;
        if v["id"] != id {
            return Err(Error::Protocol);
        }
        match v["state"].as_str() {
            Some("stored") => {
                let m: em_protocol::Message =
                    serde_json::from_value(v["message"].clone()).map_err(|_| Error::Protocol)?;
                m.validate().map_err(|_| Error::Protocol)?;
                if m.from != *name
                    || (m.id != id
                        && !matches!(v["message"]["kind"].as_str(), Some("ask" | "cancel")))
                {
                    return Err(Error::Binding);
                }
            }
            Some("absent" | "unsettled") if v.get("message").is_none() => (),
            _ => return Err(Error::Protocol),
        }
        Ok(v)
    }
}
async fn open((path, id): (PathBuf, String)) -> Result<Arc<Mutex<Journal>>> {
    let j = tokio::task::spawn_blocking(move || Journal::open(path, id))
        .await
        .map_err(|_| Error::Storage)??;
    Ok(Arc::new(Mutex::new(j)))
}
impl Profiles {
    /// Works during outages, without a network connection.
    pub async fn pending(&self, alias: &str, c: &Credential) -> Result<Value> {
        let p = self.load(alias, c)?;
        if p.mode == Mode::Observer {
            return Ok(json!([]));
        }
        if matches!(p.mode, Mode::Agent { .. }) {
            return supervision::pending(self, &p, c);
        }
        let j = open(self.database(&p, c)).await?;
        tokio::task::spawn_blocking(move || j.lock().map_err(|_| Error::Storage)?.pending())
            .await
            .map_err(|_| Error::Storage)?
    }
}
impl History<'_> {
    async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Journal) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let j = self.journal.clone();
        tokio::task::spawn_blocking(move || {
            let mut lock = j.lock().map_err(|_| Error::Storage)?;
            f(&mut lock)
        })
        .await
        .map_err(|_| Error::Storage)?
    }
    pub async fn send(&mut self, kind: &str, to: &str, text: &str) -> Result<Value> {
        if text.trim().is_empty() || text.chars().count() > em_protocol::MAX_CONTENT {
            return Err(Error::TooLarge);
        }
        let id = new_id("msg_");
        let mut d = json!({"kind":kind,"id":id,"parts":[{"type":"text","text":text}]});
        match kind {
            "ask" | "inform" if name_ok(to) => d["to"] = json!([to]),
            "cancel" if id_ok(to, "msg_") => d["reply_to"] = json!(to),
            _ => return Err(Error::Rejected),
        }
        wire::frame(MAX_ID, "message.send", d.clone(), self.remote.request)?;
        self.write(move |j| j.prepare(&d)).await?;
        self.recover(&id).await
    }
    /// Resolve one original intent. An absent receipt permits only the identical
    /// draft to be retried, with the original ID and the same profile binding.
    pub async fn recover(&mut self, id: &str) -> Result<Value> {
        if !id_ok(id, "msg_") {
            return Err(Error::Rejected);
        }
        let key = id.to_owned();
        let (phase, d) = self.write(move |j| j.lookup(&key)).await?;
        if phase == "Recorded" {
            return Ok(d);
        }
        let first = phase == "Prepared";
        let mut stored = None;
        if first {
            let key = id.to_owned();
            self.write(move |j| j.mark(&key)).await?;
        } else {
            let receipt = self.remote.receipt(id).await?;
            match receipt["state"].as_str() {
                Some("stored") => {
                    let m = &receipt["message"];
                    if m["parts"] != d["parts"]
                        || m["kind"] != d["kind"]
                        || m["reply_to"] != d["reply_to"]
                        || (d.get("to").is_some() && m["to"] != d["to"])
                    {
                        return Err(Error::Conflict);
                    }
                    stored = Some(m["id"].clone())
                }
                Some("absent") => (),
                _ => return Err(Error::Unsettled),
            }
        }
        let result = if let Some(original) = stored {
            json!({"id":original,"repeat":true})
        } else {
            match self.remote.rpc("message.send", d.clone()).await {
                Ok(r)
                    if r["id"].as_str().is_some_and(|s| id_ok(s, "msg_"))
                        && r["repeat"].is_boolean()
                        && (r["id"] == id
                            || r["repeat"] == true
                                && matches!(d["kind"].as_str(), Some("ask" | "cancel"))) =>
                {
                    json!({"id":r["id"],"repeat":r["repeat"]})
                }
                Ok(_) => return Err(Error::Protocol),
                Err(e)
                    if first
                        && matches!(e, Error::Rejected | Error::Denied | Error::NotApplied) =>
                {
                    let key = id.to_owned();
                    self.write(move |j| j.record(&key, &json!({"refused":true,"id":key})))
                        .await?;
                    return Err(e);
                }
                Err(e) => return Err(e),
            }
        };
        let key = id.to_owned();
        let saved = result.clone();
        self.write(move |j| j.record(&key, &saved)).await?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    const ID: &str = "msg_TEST123456";
    fn draft() -> Value {
        json!({"kind":"inform","id":ID,"to":["worker"],"parts":[{"type":"text","text":"hello"}]})
    }
    #[test]
    fn c12_client_crash_schedule() {
        if let Some(dir) = std::env::var_os("EM_CLIENT_TEST_CHILD") {
            let mut j = Journal::open(PathBuf::from(dir), "bound".into()).unwrap();
            j.prepare(&draft()).unwrap();
            j.mark(ID).unwrap();
            j.record(ID, &json!({"id":ID})).unwrap();
            panic!("missing cut")
        }
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(new_id("client-check-"));
        crate::private_dir(&dir).unwrap();
        for (at, want) in [
            ("prepare.before", None),
            ("prepare.after", Some("Prepared")),
            ("send.before", Some("Prepared")),
            ("send.after", Some("MayHaveSent")),
            ("record.before", Some("MayHaveSent")),
            ("record.after", Some("Recorded")),
        ] {
            let path = dir.join(format!("{at}.sqlite"));
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "remote::journal::tests::c12_client_crash_schedule",
                ])
                .env("EM_CLIENT_TEST_CUT", at)
                .env("EM_CLIENT_TEST_CHILD", &path)
                .output()
                .unwrap();
            assert_eq!(child.status.code(), Some(86), "{at}");
            let j = Journal::open(path, "bound".into()).unwrap();
            if let Some(phase) = want {
                let (got, v) = j.lookup(ID).unwrap();
                assert_eq!(got, phase);
                if phase != "Recorded" {
                    assert_eq!(v, draft())
                } else {
                    assert_eq!(v, json!({"id":ID}))
                }
            } else {
                assert_eq!(j.pending().unwrap(), json!([]))
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn c13_exclusive_writer_and_capacity() {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(new_id("client-store-"));
        crate::private_dir(&dir).unwrap();
        let p = dir.join("test.sqlite");
        let mut j = Journal::open(p.clone(), "bound".into()).unwrap();
        assert!(matches!(
            Journal::open(p.clone(), "bound".into()),
            Err(Error::Busy)
        ));
        j.db.execute_batch(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<256)
     INSERT INTO intents(id,digest,draft,phase) SELECT 'm'||i,'',x'00','Prepared' FROM n;",
        )
        .unwrap();
        assert_eq!(j.prepare(&draft()), Err(Error::Busy));
        j.db.execute_batch("DELETE FROM intents;INSERT INTO intents(id,digest,draft,phase) VALUES('m','',zeroblob(16777216),'Prepared')").unwrap();
        assert_eq!(j.prepare(&draft()), Err(Error::Busy));
        j.db.execute_batch("DELETE FROM intents;PRAGMA query_only=ON")
            .unwrap();
        assert_eq!(j.prepare(&draft()), Err(Error::Storage));
        drop(j);
        assert!(matches!(
            Journal::open(p.clone(), "other".into()),
            Err(Error::Storage)
        ));
        std::fs::write(&p, b"").unwrap();
        assert!(matches!(
            Journal::open(p.clone(), "bound".into()),
            Err(Error::Storage)
        ));
        std::fs::remove_file(&p).unwrap();
        assert!(matches!(
            Journal::open(p, "bound".into()),
            Err(Error::Storage)
        ));
        std::fs::remove_dir_all(dir).unwrap()
    }
}
