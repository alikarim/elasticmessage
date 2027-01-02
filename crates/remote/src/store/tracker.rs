//! Outside-image reservations. A worker can acquire the catalog, but
//! never takes a resident lock or calls back into the store while holding it.
use super::*;

const WORK_CAP: i64 = 65_536;

pub(crate) struct Tracker {
    db: Arc<Mutex<Connection>>,
    root: PathBuf,
    identity: (u64, u64),
    healthy: Arc<AtomicBool>,
    pub id: String,
    pub inc: String,
}
impl Tracker {
    pub(super) fn new(i: &Inner, r: &Record) -> Self {
        Self {
            db: i.catalog.clone(),
            root: i.root.clone(),
            identity: i.identity,
            healthy: i.healthy.clone(),
            id: r.id.clone(),
            inc: r.inc.clone(),
        }
    }
    pub(crate) fn access<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut db = self.db.lock().map_err(|_| Failure::Unavailable)?;
        if !self.healthy.load(Ordering::Acquire)
            || catalog::validate(&self.root).ok() != Some(self.identity)
            || !db
                .prepare("SELECT 1 FROM rooms WHERE id=? AND incarnation=?")?
                .exists(params![self.id, self.inc])?
        {
            return Err(Failure::Unavailable);
        }
        f(&mut db)
    }

    pub(crate) fn message(&self, d: &mut em_broker::Draft, sender: &str) -> Result<()> {
        self.access(|db| {
            let Some(n) = db
                .query_row("SELECT refs FROM floors WHERE room=?", [&self.id], |r| {
                    r.get::<_, i64>(0)
                })
                .optional()?
            else {
                return Ok(());
            };
            let id = d.id.get_or_insert_with(|| new_id("msg_"));
            if !em_protocol::id_ok(id, "msg_") || d.to.iter().any(|n| !em_protocol::name_ok(n)) {
                return Err(Failure::Denied);
            }
            if let Some((inc, from)) = db
                .query_row(
                    "SELECT inc,sender FROM work WHERE room=? AND message=?",
                    params![self.id, id.as_str()],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?
            {
                // A broker answer to a replay in the same generation is safe.
                return if inc == self.inc && from == sender {
                    Ok(())
                } else {
                    Err(Failure::Conflict)
                };
            }
            if n >= WORK_CAP {
                return Err(Failure::RateLimited);
            }
            let target = if d.kind.is_request() {
                d.to.first().map_or("", String::as_str)
            } else {
                ""
            };
            db.execute(
                "INSERT INTO work VALUES(?,?,?,?,?,?)",
                params![
                    self.id,
                    id.as_str(),
                    self.inc,
                    sender,
                    target,
                    i64::from(d.kind.is_request())
                ],
            )?;
            Ok(())
        })
    }
}

pub(super) fn verify(db: &Connection, id: &str) -> Result<()> {
    if !db
        .prepare(
            "SELECT 1 FROM floors WHERE room=?1
        AND refs=(SELECT count(*) FROM work WHERE room=?1)
        AND keys=(SELECT count(*) FROM charges WHERE room=?1)
        AND names=(SELECT count(*) FROM reservations WHERE room=?1)",
        )?
        .exists([id])?
    {
        return Err(Failure::Unavailable);
    }
    Ok(())
}

pub(super) fn verify_selection(db: &Connection, id: &str) -> Result<()> {
    require_catalog(
        !db.prepare(
            "SELECT 1 FROM restores WHERE room=? AND phase='published' AND
        (items IS NULL OR items<>(SELECT count(*) FROM inventory i WHERE i.room=restores.room
        AND i.generation=restores.generation) OR reviewed>items)",
        )?
        .exists([id])?,
    )?;
    require_catalog(!db.prepare("SELECT 1 FROM actions a LEFT JOIN restores r ON r.room=a.room AND r.op=a.operation
        WHERE a.room=? AND a.method='restore' AND (r.inc IS NULL OR (r.phase='published')<>(a.outcome IS NOT NULL))")?.exists([id])?)
}
fn require_catalog(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Failure::Unavailable)
    }
}
impl Inner {
    pub(super) fn remember_policy(&self) -> Result<()> {
        self.db(|db| {
            let tx = db.transaction()?;
            if let Some(k) = &self.recovery
                && tx
                    .prepare("SELECT 1 FROM issued WHERE token=?")?
                    .exists([&k.0])?
            {
                return Err(Failure::Denied);
            }
            for (id, p) in &self.policy.rooms {
                if tx
                    .prepare("SELECT 1 FROM images WHERE room=?")?
                    .exists([id])?
                {
                    verify(&tx, id)?;
                    verify_selection(&tx, id)?;
                }
                for k in p
                    .tokens
                    .keys()
                    .chain(p.administrators.keys())
                    .chain(p.operators.keys())
                    .chain(p.scopes.keys())
                {
                    tx.execute("INSERT OR IGNORE INTO issued VALUES(?,?)", params![id, k.0])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
    }
}
