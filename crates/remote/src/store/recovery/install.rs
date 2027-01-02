use super::*;
use backup::Image;
use em_broker::{Broker, RestoreCounts};
use std::io::{Read, Write};

const LIVE: &str = "('open','accepted','uncertain','escalated')";

pub(super) fn valid_pair(m: &Connection, b: &Connection, room: &str, inc: &str) -> Result<()> {
    integrity(m)?;
    integrity(b)?;
    require(m.prepare("SELECT 1 FROM activation WHERE room_id=? AND incarnation=? AND
        phase='active' AND recovery_cut_ms IS NULL AND unknown_downtime=0 AND
        next_lease>(SELECT COALESCE(MAX(lease_id),0) FROM leases)")?.exists(params![room,inc])? &&
        !m.prepare("SELECT 1 FROM operations WHERE state NOT IN ('Confirmed','Aborted')
            UNION ALL SELECT 1 FROM expiry_targets UNION ALL SELECT 1 FROM participants p
            LEFT JOIN epoch_floor e USING(participant_id) WHERE e.last_reserved IS NULL
            OR e.last_reserved<(SELECT COALESCE(MAX(lease_epoch),0) FROM leases l WHERE l.participant_id=p.participant_id)")?.exists([])?)?;
    let mut sessions =
        b.prepare("SELECT id,agent,pid,pid_start,host,state<>'gone' FROM sessions")?;
    let mut check = m.prepare(
        "SELECT 1 FROM leases JOIN participants USING(participant_id)
        WHERE session_id=? AND name=? AND lease_id=? AND lease_epoch=? AND host_id=? AND
        (state IN ('online','disconnected'))=?",
    )?;
    let mut rows = sessions.query([])?;
    let mut n = 0i64;
    while let Some(r) = rows.next()? {
        require(check.exists(params![
            r.get_ref(0)?,
            r.get_ref(1)?,
            r.get_ref(2)?,
            r.get_ref(3)?,
            r.get_ref(4)?,
            r.get_ref(5)?
        ])?)?;
        n += 1;
    }
    require(n == m.query_row("SELECT count(*) FROM leases", [], |r| r.get::<_, i64>(0))?)
}

pub(super) fn verify(path: &Path, room: &str, inc: &str) -> Result<()> {
    let m = connect(&path.join("meta.db"))?;
    let b = connect(&path.join("em.db"))?;
    valid_pair(&m, &b, room, inc)?;
    require(!b.prepare(&format!("SELECT 1 FROM sessions WHERE state<>'gone'
        UNION ALL SELECT 1 FROM deliveries WHERE state IN ('queued','claimed') OR deliver_at IS NOT NULL
        UNION ALL SELECT 1 FROM obligations o JOIN messages m ON m.seq=o.message_seq
        WHERE o.state IN {LIVE} AND (o.time_unknown<>1 OR o.start_at IS NOT NULL OR o.outcome_at IS NOT NULL
        OR (m.kind='task' AND (o.state<>'uncertain' OR o.interrupted<>1))
        OR (m.kind='ask' AND o.state<>'escalated'))"))?.exists([])? &&
        !m.prepare("SELECT 1 FROM allow_tasks_from UNION ALL SELECT 1 FROM leases WHERE state IN ('online','disconnected')")?.exists([])?)
}

struct Plan {
    op: String,
    generation: i64,
    target: Record,
    image: Image,
    digest: String,
    lease: i64,
    epoch: i64,
    now: i64,
}

impl Inner {
    fn plan(&self, old: &Record) -> Result<Plan> {
        self.db(|db|{
            tracker::verify(db,&old.id)?;
            let (op,generation,slot,inc,cut,text,digest,lease,epoch,now)=db.query_row(
                "SELECT r.op,r.generation,r.slot,r.inc,r.cut,i.manifest,i.digest,f.lease,f.epoch,f.clock
                 FROM restores r JOIN images i USING(room,cut) JOIN floors f USING(room)
                 JOIN actions a ON a.room=r.room AND a.operation=r.op
                 WHERE r.room=? AND r.old_slot=? AND r.phase<>'published' AND a.expected=? AND a.outcome IS NULL",
                params![old.id,old.slot,old.version],|r|Ok((r.get(0)?,r.get(1)?,r.get::<_,String>(2)?,r.get(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?,r.get(6)?,r.get::<_,i64>(7)?,r.get::<_,i64>(8)?,r.get::<_,i64>(9)?)))?;
            let image:Image=serde_json::from_str(&text).map_err(|_|Failure::Unavailable)?;
            require(slot.len()==14 && slot.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit())
                && slot!=old.slot && image.room==old.id && image.cut==cut && em_protocol::id_ok(&cut,"cut_")
                && lease>=image.lease && epoch>=image.epoch && now>=image.clock
                && lease<9007199254740991 && epoch<9007199254740991)?;
            let target=Record{slot,inc,version:old.version+1,state:"suspended".into(),possible:false,seal:None,..old.clone()};
            Ok(Plan{op,generation,target,image,digest,lease,epoch,now})
        })
    }

    // Rebuild even a sealed but unpublished target on restart. Only the
    // catalog transaction at the end selects a slot for normal startup.
    pub(super) fn install(&self, old: &Record) -> Result<Receipt> {
        let p = self.plan(old)?;
        let r = &p.target;
        let path = r.path(self);
        let root = self.root.join("images");
        catalog::private(&root, true)?;
        let src = root.join(p.image.cut.to_ascii_lowercase());
        require(lifecycle::seal(&src, false)? == p.digest)?;
        self.reclaim(r)?;
        let mut dir = Directory::open(
            &r.id,
            &path,
            OpenMode::CreateNew,
            Box::new(DenyAll),
            Some(&r.inc),
            None,
        )?;
        let hold = path.join("restore_hold");
        let mut marker = private_file(&hold)?;
        marker.write_all(r.inc.as_bytes())?;
        marker.sync_all()?;
        File::open(&path)?.sync_all()?;
        cut("before_copy");
        for name in ["meta.db", "em.db"] {
            let from = src.join(name);
            let to = path.join(name);
            catalog::private(&from, false)?;
            let mut input = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(from)?;
            let mut output = OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(to)?;
            let index = usize::from(name == "em.db");
            let len = p.image.sizes[index];
            require(
                len <= 512 << 20
                    && std::io::copy(&mut (&mut input).take(len + 1), &mut output)? == len,
            )?;
            output.sync_all()?;
            require(backup::fingerprint(&path.join(name))? == p.image.hashes[index])?;
            cut(name);
        }
        require(lifecycle::seal(&src, false)? == p.digest)?;
        File::open(&path)?.sync_all()?;
        cut("copy_sync");
        let mut m = connect(&path.join("meta.db"))?;
        let b = connect(&path.join("em.db"))?;
        valid_pair(&m, &b, &p.image.room, &p.image.inc)?;
        let counts = preimage(&b)?;
        cut("validated");
        self.stage_inventory(&p, &b)?;
        drop(b);
        cut("staged");
        let mut broker = Broker::open(&path.join("em.db")).map_err(|_| Failure::Unavailable)?;
        cut("before_broker");
        require(
            broker
                .quarantine_after_restore(p.now / 1000)
                .map_err(|_| Failure::Unavailable)?
                == counts,
        )?;
        cut("broker");
        self.fence(&p, &mut m, &broker)?;
        drop(broker);
        drop(m);
        cut("metadata");
        let summary = encode(&[
            counts.sessions_fenced,
            counts.tasks_held,
            counts.questions_held,
            counts.deliveries_withdrawn,
        ])?;
        self.db(|db|{
            require(db.execute("UPDATE restores SET phase='quarantined',counts=?,lease=?,epoch=?,high=? WHERE inc=? AND phase='staged'",
                params![summary,p.lease,p.epoch,p.image.high,r.inc])?==1)
        })?;
        cut("quarantined");
        verify(&path, &r.id, &r.inc)?;
        fs::remove_file(hold)?;
        File::open(&path)?.sync_all()?;
        cut("unhold");
        dir.publish()?;
        drop(dir);
        cut("manifest");
        let seal = lifecycle::seal(&path, true)?;
        self.db(|db| {
            require(
                db.execute(
                    "UPDATE restores SET phase='sealed',seal=? WHERE inc=? AND phase='quarantined'",
                    params![seal, r.inc],
                )? == 1,
            )
        })?;
        cut("sealed");
        {
            let _dir = Directory::open(
                &r.id,
                &path,
                OpenMode::Resume,
                Box::new(DenyAll),
                Some(&r.inc),
                None,
            )?;
            verify(&path, &r.id, &r.inc)?;
        }
        require(lifecycle::seal(&path, false)? == seal)?;
        let receipt = r.receipt();
        self.db(|db| {
            let tx = db.transaction()?;
            tracker::verify(&tx, &r.id)?;
            require(
                tx.execute(
                    "UPDATE rooms SET slot=?,incarnation=?,version=?,state='suspended',
                possible_live=0,high=0,seal=?,policy=policy+1 WHERE id=? AND slot=? AND version=?",
                    params![r.slot, r.inc, r.version, seal, r.id, old.slot, old.version],
                )? == 1,
            )?;
            require(
                tx.execute(
                    "UPDATE restores SET phase='published' WHERE inc=? AND phase='sealed'",
                    [&r.inc],
                )? == 1,
            )?;
            require(
                tx.execute(
                    "UPDATE actions SET outcome=? WHERE room=? AND operation=? AND outcome IS NULL",
                    params![encode(&receipt)?, r.id, p.op],
                )? == 1,
            )?;
            audit::event(
                &tx,
                "quarantined",
                Some(r),
                p.now / 1000,
                (counts.tasks_held + counts.questions_held) as i64,
            )?;
            cut("before_publish");
            tx.commit()?;
            Ok(())
        })?;
        cut("published");
        Ok(receipt)
    }

    fn stage_inventory(&self, p: &Plan, b: &Connection) -> Result<()> {
        let id = &p.target.id;
        self.db(|db|{
            let tx=db.transaction()?;
            tx.execute("DELETE FROM inventory WHERE room=? AND generation=?",params![id,p.generation])?;
            {
                let mut record=tx.prepare("INSERT INTO inventory VALUES(?,?,?,?,?,?,?)")?;
                let mut q=b.prepare("SELECT m.id,m.sender,d.recipient FROM deliveries d JOIN messages m ON m.seq=d.message_seq
                    WHERE d.state IN ('queued','claimed')")?;
                let mut rows=q.query([])?;
                while let Some(r)=rows.next()? {
                    record.execute(params![id,p.generation,r.get_ref(0)?,r.get_ref(1)?,r.get_ref(2)?,"withdrawn",0])?;
                }
                // Include even ambiguous reservations. No matching message
                // is synthesized in the broker. A restored open row may also
                // have completed or advanced after the image was taken.
                let mut q=tx.prepare("SELECT message,sender,debtor,attempt FROM work WHERE room=?")?;
                let mut rows=q.query([id])?;
                let mut image=b.prepare("SELECT o.attempt FROM messages m LEFT JOIN obligations o ON m.seq=o.message_seq WHERE m.id=?")?;
                while let Some(r)=rows.next()?{
                    let prior=image.query_row([r.get_ref(0)?],|r|r.get::<_,Option<i64>>(0)).optional()?;
                    let reason=match prior {
                        None=>"missing",
                        Some(None)=>continue,
                        Some(Some(a)) if a<r.get::<_,i64>(3)?=>"advanced",
                        _=>"review"
                    };
                    record.execute(params![id,p.generation,r.get_ref(0)?,r.get_ref(1)?,r.get_ref(2)?,reason,r.get_ref(3)?])?;
                }
            }
            require(tx.execute("UPDATE restores SET phase='staged',
                items=(SELECT count(*) FROM inventory i WHERE i.room=restores.room AND i.generation=restores.generation)
                WHERE inc=?",[&p.target.inc])?==1)?;
            tx.commit()?;
            Ok(())
        })
    }
    fn fence(&self, p: &Plan, m: &mut Connection, b: &Broker) -> Result<()> {
        let r = &p.target;
        let tx = m.transaction()?;
        tx.execute(
            "UPDATE leases SET state='evicted' WHERE state IN ('online','disconnected')",
            [],
        )?;
        tx.execute("DELETE FROM allow_tasks_from", [])?;
        self.db(|db|{
            let mut name=db.prepare("SELECT retired FROM reservations WHERE room=? AND name=? AND owner=? AND mode=?")?;
            let mut q=tx.prepare("SELECT name,owner_account_id,mode,status FROM participants")?;
            let mut rows=q.query([])?;
            while let Some(row)=rows.next()?{
                let n:String=row.get(0)?;
                let mode:String=row.get(2)?;
                let retired:bool=name.query_row(params![r.id,n,row.get_ref(1)?,mode],|r|r.get(0))?;
                if retired && row.get::<_,String>(3)?=="active" {
                    if mode=="history" { b.remove_route(&n,&r.id).map_err(|_|Failure::Unavailable)?; }
                    tx.execute("UPDATE participants SET status='retired',generation=generation+1 WHERE name=?",[n])?;
                }
            }
            Ok(())
        })?;
        cut("before_floor");
        tx.execute(
            "UPDATE epoch_floor SET last_reserved=MAX(last_reserved,?)",
            [p.epoch],
        )?;
        require(tx.execute("UPDATE activation SET incarnation=?,next_lease=MAX(next_lease,?),unknown_downtime=0
            WHERE room_id=? AND incarnation=?",params![r.inc,p.lease+1,r.id,p.image.inc])?==1)?;
        // No live authority remains. Use a new anchor after fencing and
        // carry the highest outside time forward even on a different boot.
        tx.execute(
            "UPDATE anchor SET broker_ms=MAX(broker_ms,?),boot=?,elapsed_ms=?",
            params![
                p.now,
                em_clock::boot(),
                em_clock::elapsed().as_millis() as i64
            ],
        )?;
        cut("before_metadata");
        tx.commit()?;
        Ok(())
    }
}

fn preimage(b: &Connection) -> Result<RestoreCounts> {
    let count =
        |sql: &str| -> Result<u64> { Ok(b.query_row(sql, [], |r| r.get::<_, i64>(0))? as u64) };
    let live = |kind: &str| {
        count(&format!(
            "SELECT count(*) FROM obligations o JOIN messages m ON m.seq=o.message_seq WHERE o.state IN {LIVE} AND m.kind='{kind}'"
        ))
    };
    Ok(RestoreCounts {
        tasks_held: live("task")?,
        questions_held: live("ask")?,
        deliveries_withdrawn: count(
            "SELECT count(*) FROM deliveries WHERE state IN ('queued','claimed')",
        )?,
        sessions_fenced: count("SELECT count(*) FROM sessions WHERE state<>'gone'")?,
    })
}
