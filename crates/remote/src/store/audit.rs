use super::*;
use std::io::Write;

const KINDS: [&str; 24] = [
    "create",
    "import",
    "suspend",
    "resume",
    "archive",
    "reopen",
    "delete",
    "member",
    "token",
    "busy",
    "expired",
    "evicted",
    "retry",
    "close",
    "recovered",
    "unauthenticated",
    "denied",
    "stale",
    "overload",
    "invalid",
    "unavailable",
    "backup",
    "quarantined",
    "reviewed",
];
const ROTATE: u64 = 4 << 20;

#[derive(Default)]
pub(super) struct Telemetry {
    pub sink_errors: AtomicUsize,
    pub ticks: AtomicUsize,
    pub lag: AtomicUsize,
    counts: [AtomicUsize; 24],
    pending: [AtomicUsize; 6],
    dropped: AtomicUsize,
    latency: [AtomicUsize; 6],
}
impl Telemetry {
    pub fn latency(&self, start: Instant, drain: bool) {
        let index = match start.elapsed().as_millis() {
            0..=10 => 0,
            11..=100 => 1,
            _ => 2,
        };
        self.latency[index + if drain { 3 } else { 0 }].fetch_add(1, Ordering::Relaxed);
    }
}
pub(super) fn event(
    db: &Connection,
    kind: &str,
    r: Option<&Record>,
    stamp: i64,
    count: i64,
) -> Result<()> {
    if !KINDS.contains(&kind) {
        return Err(Failure::Unavailable);
    }
    db.execute(
        "INSERT INTO events(kind,stamp,slot,version,count) VALUES(?,?,?,?,?)",
        params![kind, stamp, r.map(|r| &r.slot), r.map(|r| r.version), count],
    )?;
    Ok(())
}
impl Inner {
    // Per-room high water and insert commit together. A crash before the
    // room ack repeats the transfer without creating another catalog event.
    pub(super) fn collect(&self, id: &str, room: &Room, exclusive: bool) -> Result<()> {
        loop {
            let read = |s: &mut crate::room::State| {
                s.registry.as_ref().ok_or(Failure::Unavailable)?.events()
            };
            let events = if exclusive {
                room.barrier(read)?
            } else {
                room.sample(read)?
            };
            let Some(&(last, _, _)) = events.last() else {
                return Ok(());
            };
            let r = self.record(id)?.ok_or(Failure::Unavailable)?;
            self.db(|db| {
                let tx = db.transaction()?;
                let high: i64 =
                    tx.query_row("SELECT high FROM rooms WHERE id=?", [id], |row| row.get(0))?;
                for (seq, kind, ms) in &events {
                    if *seq > high {
                        event(&tx, kind, Some(&r), ms / 1000, 1)?;
                    }
                }
                tx.execute(
                    "UPDATE rooms SET high=MAX(high,?) WHERE id=?",
                    params![last, id],
                )?;
                tx.commit()?;
                Ok(())
            })?;
            let ack = move |s: &mut crate::room::State| {
                s.registry
                    .as_ref()
                    .ok_or(Failure::Unavailable)?
                    .ack_events(last)
            };
            if exclusive {
                room.barrier(ack)?;
            } else {
                room.sample(ack)?;
            }
            if events.len() < 128 {
                return Ok(());
            }
        }
    }
    pub(super) fn export(&self) -> Result<()> {
        let (batch, last) = self.db(|db| {
            let tx = db.transaction()?;
            let lag: i64 = tx.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
            self.stats.lag.store(lag as usize, Ordering::Relaxed);
            for (ix, bucket) in self.stats.pending.iter().enumerate() {
                let n = bucket.swap(0, Ordering::Relaxed);
                if n == 0 {
                    continue;
                }
                if lag >= 61440 {
                    self.stats.dropped.fetch_add(n, Ordering::Relaxed);
                } else {
                    let at = em_clock::wall().as_secs() as i64;
                    event(&tx, KINDS[ix + 15], None, at, n as i64)?;
                }
            }
            let mut batch = Vec::new();
            let mut last = 0;
            {
                let mut select = tx.prepare(
                    "SELECT seq,kind,stamp,slot,version,count
                     FROM events ORDER BY seq LIMIT 256",
                )?;
                let mut rows = select.query([])?;
                while let Some(row) = rows.next()? {
                    last = row.get::<_, i64>(0)?;
                    let raw: String = row.get(1)?;
                    let kind = KINDS
                        .iter()
                        .position(|k| *k == raw)
                        .ok_or(Failure::Unavailable)?;
                    let room: Option<String> = row.get(3)?;
                    let n: i64 = row.get(5)?;
                    let line = json!({
                        "event_id": last,
                        "kind": KINDS[kind],
                        "time_s": row.get::<_,i64>(2)?,
                        "room": room.map(|id|sha(id.as_bytes())[..16].to_owned()),
                        "generation": row.get::<_,Option<i64>>(4)?,
                        "count": n
                    });
                    batch.push((kind, n, line));
                }
            }
            tx.commit()?;
            Ok((batch, last))
        })?;
        if batch.is_empty() {
            return Ok(());
        }
        let dir = self.root.join("control");
        let log = dir.join("audit.jsonl");
        if log.try_exists()? {
            catalog::private(&log, false)?;
            if log.metadata()?.len() >= ROTATE {
                for i in (1..4).rev() {
                    let from = dir.join(format!("audit.{i}"));
                    if from.try_exists()? {
                        catalog::private(&from, false)?;
                        fs::rename(from, dir.join(format!("audit.{}", i + 1)))?;
                    }
                }
                fs::rename(&log, dir.join("audit.1"))?;
            }
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&log)?;
        // An interrupted append can leave a partial line. Separate it from
        // this replay without rewriting any bytes in the sink.
        if file.metadata()?.len() != 0 {
            use std::os::unix::fs::FileExt;
            let mut tail = [0u8; 1];
            file.read_exact_at(&mut tail, file.metadata()?.len() - 1)?;
            if tail[0] != b'\n' {
                file.write_all(b"\n")?;
            }
        }
        for (_, _, line) in &batch {
            writeln!(file, "{line}")?;
        }
        file.sync_all()?;
        File::open(dir)?.sync_all()?;
        #[cfg(test)]
        if std::env::var_os("EM_STORE_CHILD").is_some()
            && std::env::var("EM_STORE_CUT").as_deref() == Ok("appended")
        {
            std::process::exit(87);
        }
        self.db(|db| {
            db.execute("DELETE FROM events WHERE seq<=?", [last])?;
            Ok(())
        })?;
        for (kind, n, _) in batch {
            if kind < 15 {
                self.stats.counts[kind].fetch_add(n as usize, Ordering::Relaxed);
            }
        }
        Ok(())
    }
    fn metrics(&self) -> Result<Value> {
        let mut counts = json!({});
        for (i, k) in KINDS.iter().enumerate() {
            counts[*k] = json!(self.stats.counts[i].load(Ordering::Relaxed));
        }
        let mut rooms = json!({"active":0,"suspended":0,"archived":0,"deleted":0,"creating":0});
        let mut lag = self.db(|db| {
            for k in ["active", "suspended", "archived", "deleted", "creating"] {
                rooms[k] = json!(db.query_row(
                    "SELECT count(*) FROM rooms WHERE state=?",
                    [k],
                    |r| r.get::<_, i64>(0)
                )?);
            }
            Ok(db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))?)
        })?;
        let (mut online, mut grace, mut queued, mut held, mut incomplete) = (0, 0, 0, 0, false);
        for slot in self.slots.values() {
            held += usize::from(slot.held.load(Ordering::Acquire));
            let Ok(local) = slot.local.try_lock() else {
                incomplete = true;
                continue;
            };
            if let Some(w) = &local.worker {
                queued += w.room.queued();
                match w
                    .room
                    .sample(|s| s.registry.as_ref().ok_or(Failure::Unavailable)?.gauges())
                {
                    Ok((a, b, n)) => {
                        online += a;
                        grace += b;
                        lag += n;
                    }
                    Err(_) => incomplete = true,
                }
            }
        }
        Ok(
            json!({"rooms":rooms,"residents":self.limits.workers-self.workers.available_permits(),
            "pending_loads":2-self.loads.available_permits(),"queued":queued,
            "bytes":(64<<20)-self.budget.bytes.available_permits(),"online":online,"disconnected":grace,
            "held":held,"incomplete":incomplete,"audit_lag":lag,"counters":counts,
            "latency_buckets":self.stats.latency.each_ref().map(|n|n.load(Ordering::Relaxed)),
            "sink_errors":self.stats.sink_errors.load(Ordering::Relaxed),
            "dropped":self.stats.dropped.load(Ordering::Relaxed),"storage_pressure":self.full.load(Ordering::Acquire)}),
        )
    }
}
impl LocalRoomStore {
    pub(crate) fn reject(&self, f: Failure) {
        let index = match f {
            Failure::Unauthenticated => 0,
            Failure::Denied => 1,
            Failure::StaleEpoch => 2,
            Failure::RateLimited => 3,
            Failure::Unavailable => 5,
            _ => 4,
        };
        self.0.stats.counts[15 + index].fetch_add(1, Ordering::Relaxed);
        self.0.stats.pending[index].fetch_add(1, Ordering::Relaxed);
    }
    pub async fn metrics(&self, key: Credential) -> Result<Value> {
        if key != self.0.policy.metrics {
            return Err(Failure::Denied);
        }
        let store = self.clone();
        tokio::task::spawn_blocking(move || store.0.metrics())
            .await
            .map_err(|_| Failure::Unavailable)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn m11_full_outbox_preserves_barriers_and_replay() {
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let root = parent.join(new_id("em-outbox-"));
        let provision = Credential::bearer("fixture-provision").unwrap();
        let manager = Credential::bearer("fixture-admin").unwrap();
        let room = RoomPolicy {
            owner: "owner".into(),
            administrators: [(manager.clone(), "owner".to_owned())].into(),
            ..Default::default()
        };
        let policy = StorePolicy {
            provisioners: [(provision.clone(), "owner".into())].into(),
            metrics: Credential::bearer("fixture-metrics").unwrap(),
            rooms: [("first".into(), room.clone()), ("second".into(), room)].into(),
        };
        // Open directly to keep the exporter paused for this cut.
        let i = Inner::open(&root, OpenMode::CreateNew, policy, Limits::default()).unwrap();
        let create = |id| i.transition(&provision, id, "op_1234567890", 0, "create", None);
        let original = create("first").unwrap();
        i.db(|db| {
            db.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<61439)
                 INSERT INTO events(kind,stamp,count) SELECT 'denied',0,1 FROM n;",
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(create("second"), Err(Failure::RateLimited));
        assert_eq!(create("first").unwrap(), original);
        assert_eq!(
            i.transition(&manager, "first", "op_1234567891", 1, "suspend", None)
                .unwrap()
                .state,
            "suspended"
        );
        i.export().unwrap();
        assert!(create("second").is_ok());
        // Simulate a sink offline long enough to consume the emergency
        // reserve. The next barrier must recover when export is available.
        i.db(|db| {
            db.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<4350)
                 INSERT INTO events(kind,stamp,count) SELECT 'denied',0,1 FROM n;",
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            i.transition(&manager, "second", "op_1234567891", 1, "suspend", None),
            Err(Failure::Unavailable)
        );
        assert!(!i.healthy.load(Ordering::Acquire));
        drop(i);
        let room = RoomPolicy {
            owner: "owner".into(),
            administrators: [(manager.clone(), "owner".into())].into(),
            ..Default::default()
        };
        let policy = StorePolicy {
            provisioners: [(provision, "owner".into())].into(),
            metrics: Credential::bearer("fixture-metrics").unwrap(),
            rooms: [("first".into(), room.clone()), ("second".into(), room)].into(),
        };
        let recovered =
            LocalRoomStore::open(&root, OpenMode::Resume, policy, Limits::default()).unwrap();
        let result = recovered
            .0
            .transition(&manager, "second", "op_1234567891", 1, "suspend", None)
            .unwrap();
        assert_eq!(result.state, "suspended");
        drop(recovered);
        fs::remove_dir_all(root).unwrap();
    }
}
