use super::*;
use rusqlite::backup::{Backup, StepResult};
use std::io::{Read, Write};

#[derive(Serialize, Deserialize)]
pub(super) struct Image {
    pub room: String,
    pub inc: String,
    pub cut: String,
    version: i64,
    pub clock: i64,
    pub lease: i64,
    pub epoch: i64,
    pub high: i64,
    operations: i64,
    pub sizes: [u64; 2],
    pub hashes: [String; 2],
}

pub(super) fn fingerprint(path: &Path) -> Result<String> {
    catalog::private(path, false)?;
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let mut remaining = file.metadata()?.len();
    require(remaining <= 512 << 20)?;
    let mut buf = vec![0; 65536];
    let mut hash = remaining.to_string();
    while remaining > 0 {
        let n = remaining.min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..n])?;
        hash = sha(format!("{hash}{}", sha(&buf[..n])).as_bytes());
        remaining -= n as u64;
    }
    Ok(hash)
}

fn copy(db: &Connection, path: &Path, start: Instant) -> Result<u64> {
    // One worker barrier owns both source connections throughout both
    // backup handles. In particular, no ordinary tick can split this cut.
    let n: i64 = db.query_row(
        "SELECT page_count*page_size FROM pragma_page_count,pragma_page_size",
        [],
        |r| r.get(0),
    )?;
    if !(1..=512 << 20).contains(&n) {
        return Err(Failure::TooLarge);
    }
    let file = private_file(path)?;
    let mut dst = connect(path)?;
    {
        let handle = Backup::new(db, &mut dst)?;
        loop {
            if start.elapsed() > Duration::from_secs(5) {
                return Err(Failure::RateLimited);
            }
            match handle.step(256)? {
                StepResult::Done => break,
                StepResult::More => {}
                _ => return Err(Failure::Conflict),
            }
        }
    }
    dst.execute_batch("PRAGMA journal_mode=DELETE;")?;
    integrity(&dst)?;
    drop(dst);
    file.sync_all()?;
    Ok(file.metadata()?.len())
}

fn seed(tx: &Connection, m: &Connection, b: &Connection, img: &Image) -> Result<()> {
    let id = &img.room;
    tx.execute(
        "INSERT INTO floors(room,lease,epoch,clock) VALUES(?,?,?,?)
        ON CONFLICT(room) DO UPDATE SET lease=MAX(lease,excluded.lease),
        epoch=MAX(epoch,excluded.epoch),clock=MAX(clock,excluded.clock)",
        params![id, img.lease, img.epoch, img.clock],
    )?;
    let mut names =
        m.prepare("SELECT name,owner_account_id,mode,status='retired' FROM participants")?;
    let mut rows = names.query([])?;
    while let Some(r) = rows.next()? {
        require(
            tx.execute(
                "INSERT INTO reservations VALUES(?,?,?,?,?)
            ON CONFLICT(room,name) DO UPDATE SET retired=MAX(retired,excluded.retired)
            WHERE owner=excluded.owner AND mode=excluded.mode",
                params![
                    id,
                    r.get_ref(0)?,
                    r.get_ref(1)?,
                    r.get_ref(2)?,
                    r.get_ref(3)?
                ],
            )? == 1,
        )?;
    }
    let mut charges =
        m.prepare("SELECT operation_id,account_key FROM operations WHERE method<>'system.expire'")?;
    let mut rows = charges.query([])?;
    while let Some(r) = rows.next()? {
        tx.execute(
            "INSERT OR IGNORE INTO charges VALUES(?,?,?,?)",
            params![id, r.get_ref(0)?, r.get_ref(1)?, img.inc],
        )?;
    }
    let mut live=b.prepare("SELECT m.id,m.sender,o.debtor,o.attempt FROM obligations o
        JOIN messages m ON m.seq=o.message_seq WHERE o.state IN ('open','uncertain','accepted','escalated') LIMIT 65537")?;
    let mut rows = live.query([])?;
    while let Some(r) = rows.next()? {
        tx.execute(
            "INSERT INTO work VALUES(?,?,?,?,?,?) ON CONFLICT(room,message)
            DO UPDATE SET attempt=MAX(attempt,excluded.attempt)",
            params![
                id,
                r.get_ref(0)?,
                img.inc,
                r.get_ref(1)?,
                r.get_ref(2)?,
                r.get_ref(3)?
            ],
        )?;
    }
    if tx
        .prepare("SELECT 1 FROM floors WHERE room=? AND refs>65536")?
        .exists([id])?
        || b.prepare(
            "SELECT 1 FROM deliveries WHERE state IN ('queued','claimed') LIMIT 1 OFFSET 65536",
        )?
        .exists([])?
    {
        return Err(Failure::RateLimited);
    }
    tracker::verify(tx, id)
}

impl Inner {
    pub(super) fn discard_unpublished(&self, id: &str) -> Result<()> {
        let job = self.db(|db| {
            Ok(db
                .query_row("SELECT cut FROM copying WHERE room=?", [id], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?)
        })?;
        if let Some(cut) = job {
            let dir = self.root.join("images");
            catalog::private(&dir, true)?;
            require(em_protocol::id_ok(&cut, "cut_"))?;
            self.db(|db| {
                require(
                    !db.prepare("SELECT 1 FROM images WHERE cut=?")?
                        .exists([&cut])?,
                )
            })?;
            let path = dir.join(cut.to_ascii_lowercase());
            if path.try_exists()? {
                discard(&path)?;
            }
            File::open(dir)?.sync_all()?;
            self.db(|db| {
                db.execute("DELETE FROM copying WHERE cut=?", [&cut])?;
                Ok(())
            })?;
        }
        Ok(())
    }
    pub(super) fn capture(
        &self,
        r: &Record,
        local: &mut Resident,
        op: String,
        digest: String,
        actor: String,
    ) -> Result<Receipt> {
        self.discard_unpublished(&r.id)?;
        let room = self.load(r, local)?.clone();
        let slot = self.slot(&r.id)?;
        let dir = self.root.join("images");
        if !dir.try_exists()? {
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
            File::open(&self.root)?.sync_all()?;
        }
        catalog::private(&dir, true)?;
        let cut = new_id("cut_");
        let path = dir.join(cut.to_ascii_lowercase());
        require(!path.try_exists()? && !path.with_extension("activation").try_exists()?)?;
        self.db(|db| {
            db.execute("INSERT INTO copying VALUES(?,?)", params![cut, r.id])?;
            Ok(())
        })?;
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        let record = r.clone();
        room.block();
        slot.held.store(true, Ordering::Release);
        slot.cancel.send_replace(());
        let operation = op.clone();
        let target = path.clone();
        let outcome = self.collect(&r.id, &room, true).and_then(|_| {
            room.barrier(move |s| {
                let (tracker, m, b) = s.cut_sources()?;
                let r = record;
                let start = Instant::now();
                let meta = target.join("meta.db");
                let broker = target.join("em.db");
                let first = copy(m, &meta, start)?;
                super::cut("backup_meta");
                let sizes = [first, copy(b, &broker, start)?];
                install::valid_pair(&connect(&meta)?, &connect(&broker)?, &r.id, &r.inc)?;
                super::cut("backup_pair");
                let image = Image {
                    room: r.id.clone(),
                    inc: r.inc.clone(),
                    version: r.version,
                    cut: cut.clone(),
                    sizes,
                    hashes: [fingerprint(&meta)?, fingerprint(&broker)?],
                    high: b.query_row("SELECT COALESCE(MAX(seq),0) FROM messages", [], |r| {
                        r.get(0)
                    })?,
                    clock: m.query_row("SELECT broker_ms FROM anchor", [], |r| r.get(0))?,
                    lease: m.query_row("SELECT next_lease-1 FROM activation", [], |r| r.get(0))?,
                    epoch: m.query_row(
                        "SELECT COALESCE(MAX(last_reserved),0) FROM epoch_floor",
                        [],
                        |r| r.get(0),
                    )?,
                    operations: m.query_row(
                        "SELECT COALESCE(MAX(seq),0) FROM operations",
                        [],
                        |r| r.get(0),
                    )?,
                };
                let manifest = encode(&image)?;
                let mut file = private_file(&target.with_extension("activation"))?;
                file.write_all(manifest.as_bytes())?;
                file.sync_all()?;
                File::open(&target)?.sync_all()?;
                File::open(dir)?.sync_all()?;
                let seal = lifecycle::seal(&target, false)?;
                let mut result = r.receipt();
                result.inventory = Some(cut.clone());
                tracker.access(|db| {
                    let tx = db.transaction()?;
                    seed(&tx, m, b, &image)?;
                    if start.elapsed() > Duration::from_secs(5) {
                        return Err(Failure::RateLimited);
                    }
                    tx.execute(
                        "INSERT INTO images VALUES(?,?,?,?)",
                        params![cut, r.id, manifest, seal],
                    )?;
                    tx.execute(
                        "INSERT INTO actions VALUES(?,?,?,?,'backup',?,?,?)",
                        params![r.id, op, actor, digest, r.version, cut, encode(&result)?],
                    )?;
                    audit::event(&tx, "backup", Some(&r), image.clock / 1000, 1)?;
                    tx.execute("DELETE FROM copying WHERE cut=?", [&cut])?;
                    super::cut("backup_commit");
                    tx.commit()?;
                    Ok(result)
                })
            })
        });
        if outcome.is_err() {
            // Only discard this unpublished job. An ambiguous catalog
            // commit must retain the exact selected pair.
            if self
                .db(|db| {
                    Ok(!db
                        .prepare("SELECT 1 FROM actions WHERE room=? AND operation=?")?
                        .exists(params![r.id, operation])?)
                })
                .unwrap_or(false)
            {
                self.discard_unpublished(&r.id)?;
            }
        }
        let caught_up = room.barrier(|s| s.catch_up());
        room.unblock();
        caught_up?;
        slot.held.store(false, Ordering::Release);
        outcome
    }
}

pub(super) fn discard(path: &Path) -> Result<()> {
    catalog::private(path, true)?;
    for f in fs::read_dir(path)? {
        let p = f?.path();
        catalog::private(&p, false)?;
        if ![
            "em.db",
            "meta.db",
            "em.db-journal",
            "meta.db-journal",
            "em.db-wal",
            "meta.db-wal",
            "em.db-shm",
            "meta.db-shm",
        ]
        .iter()
        .any(|n| p.file_name() == Some(std::ffi::OsStr::new(n)))
        {
            return Err(Failure::Unavailable);
        }
        fs::remove_file(p)?;
    }
    let seal = path.with_extension("activation");
    if seal.try_exists()? {
        catalog::private(&seal, false)?;
        fs::remove_file(seal)?
    }
    fs::remove_dir(path)?;
    Ok(())
}
