use super::*;
use em_broker::Broker;

#[derive(Default)]
pub(super) struct Resident {
    pub worker: Option<Worker>,
    pub ticket: Option<Ticket>,
    pub due: Option<Instant>,
}
pub(super) struct Worker {
    pub room: Room,
    _permits: Vec<OwnedSemaphorePermit>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.room.join();
    }
}
impl Inner {
    pub(super) fn launch(
        &self,
        r: &Record,
        mode: OpenMode,
        ticket: Option<Ticket>,
    ) -> Result<Room> {
        let policy = self.policy_for(r)?;
        let members = Members(
            policy.members.clone(),
            policy.owner_may_decide,
            policy.decision_revision,
        );
        let evidence = policy
            .evidence
            .map_or_else(|| Box::new(DenyAll) as Box<dyn EvidencePolicy>, |f| f());
        let path = r.path(self);
        let mut dir = Directory::open(&r.id, &path, mode, evidence, Some(&r.inc), ticket)?;
        dir.tracker = Some(Tracker::new(self, r));
        dir.health = Some(self.healthy.clone());
        let broker = Broker::open(&path.join("em.db")).map_err(|_| Failure::Unavailable)?;
        dir.validate()?;
        Room::start_inner(
            &r.id,
            broker,
            Default::default(),
            policy,
            members,
            Some(Setup {
                path: &path,
                adapter: CrossStore::Journal(Box::new(dir)),
            }),
        )
    }
    fn reserve(&self, owner: &str) -> Result<Vec<OwnedSemaphorePermit>> {
        let per_owner = self.owners.get(owner).ok_or(Failure::Unavailable)?;
        let need_owner = per_owner.available_permits() == 0;
        if need_owner || self.workers.available_permits() == 0 {
            let mut candidates = self
                .slots
                .iter()
                .filter(|(id, _)| !need_owner || self.policy.rooms[*id].owner == owner)
                .map(|(id, s)| (*s.last.lock().unwrap(), id, s))
                .collect::<Vec<_>>();
            candidates.sort_by_key(|c| c.0);
            for (last, id, slot) in candidates {
                if last.elapsed() < self.limits.idle {
                    break;
                }
                if let Ok(mut local) = slot.local.try_lock()
                    && local.worker.is_some()
                    && self.idle(id, slot, &mut local)?
                {
                    break;
                }
            }
        }
        Ok(vec![take(per_owner)?, take(&self.workers)?])
    }
    fn mark(&self, id: &str, possible: bool) -> Result<()> {
        self.db(|db| {
            if db.execute(
                "UPDATE rooms SET possible_live=? WHERE id=? AND state='active'",
                params![possible, id],
            )? != 1
            {
                return Err(Failure::Unavailable);
            }
            Ok(())
        })
    }
    pub(super) fn load<'a>(&self, r: &Record, local: &'a mut Resident) -> Result<&'a Room> {
        if local.worker.is_none() {
            let start = Instant::now();
            let _load = take(&self.loads)?;
            let permits = self.reserve(&r.owner)?;
            self.mark(&r.id, true)?;
            let room = self
                .launch(r, OpenMode::Resume, local.ticket.take())
                .inspect_err(|_| {
                    self.slots[&r.id].held.store(true, Ordering::Release);
                })?;
            local.worker = Some(Worker {
                room,
                _permits: permits,
            });
            *self.slots[&r.id].last.lock().unwrap() = Instant::now();
            self.stats.latency(start, false);
        }
        Ok(&local.worker.as_ref().unwrap().room)
    }
    fn idle(&self, id: &str, slot: &Slot, local: &mut Resident) -> Result<bool> {
        if slot.last.lock().unwrap().elapsed() < self.limits.idle
            || slot.held.load(Ordering::Acquire)
        {
            return Ok(false);
        }
        let start = Instant::now();
        let Some(worker) = &local.worker else {
            return Ok(false);
        };
        let r = self.record(id)?.ok_or(Failure::Unavailable)?;
        match worker.room.unload(r.inc) {
            Ok(ticket) => {
                self.mark(id, false)?;
                local.worker.take();
                local.ticket = Some(ticket);
                local.due = Some(Instant::now() + Duration::from_secs(60));
                self.stats.latency(start, true);
                Ok(true)
            }
            Err(Failure::RateLimited) => Ok(false),
            Err(e) => {
                slot.held.store(true, Ordering::Release);
                slot.cancel.send_replace(());
                Err(e)
            }
        }
    }
    pub(super) fn recover(&self) -> Result<()> {
        let ids = self.db(|db| {
            Ok(db
                .prepare("SELECT id FROM rooms ORDER BY possible_live DESC,id")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        for id in ids {
            // A failed critical action may own the last journal slot. Make
            // space under closed admission before retrying its publication.
            // Allow for one full room outbox, live lease expiry and recovery.
            while self.db(|db| {
                let n: i64 = db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
                Ok(n > 65536 - 8192 - 512)
            })? {
                self.export()?;
            }
            let slot = self.slot(&id).map_err(|_| Failure::Unavailable)?;
            let mut local = slot.local.lock().unwrap();
            let r = self.record(&id)?.ok_or(Failure::Unavailable)?;
            if r.owner != self.policy.rooms[&id].owner {
                return Err(Failure::Unavailable);
            }
            self.recover_image(&r)?;
            let r = self.record(&id)?.ok_or(Failure::Unavailable)?;
            self.resume_action(&r, &mut local)?;
            let r = self.record(&id)?.ok_or(Failure::Unavailable)?;
            if r.state == "active" {
                if r.possible {
                    // Recover every possibly live pair under closed admission.
                    // Only real survivors consume resident budget on restart.
                    let _maintenance = take(&self.maintenance)?;
                    let mut w = Worker {
                        room: self.launch(&r, OpenMode::Resume, None)?,
                        _permits: vec![],
                    };
                    self.collect(&id, &w.room, true)?;
                    let live = w
                        .room
                        .barrier(|s| s.registry.as_ref().ok_or(Failure::Unavailable)?.pinned())?;
                    if live {
                        w._permits = self.reserve(&r.owner).map_err(|_| Failure::Unavailable)?;
                        local.worker = Some(w);
                    } else {
                        local.ticket =
                            Some(w.room.unload(r.inc).map_err(|_| Failure::Unavailable)?);
                        self.mark(&id, false)?;
                        local.due = Some(Instant::now() + Duration::from_secs(60));
                    }
                } else {
                    local.due = Some(Instant::now() + Duration::from_secs(60));
                }
            } else if r.state == "deleted" {
                self.reclaim(&r)?;
            }
        }
        Ok(())
    }
    pub(super) fn maintain(&self) {
        if !self.healthy.load(Ordering::Acquire) {
            return;
        }
        let mut cold = 0;
        // Oldest due first even when a full sweep takes longer than the
        // periodic interval. Skip busy slots without holding a global lock.
        let mut schedule = self
            .slots
            .iter()
            .filter_map(|(id, slot)| {
                let local = slot.local.try_lock().ok()?;
                Some((local.due, id, slot))
            })
            .collect::<Vec<_>>();
        schedule.sort_by_key(|s| s.0);
        for (_, id, slot) in schedule {
            if slot.held.load(Ordering::Acquire) {
                continue;
            }
            let Ok(mut local) = slot.local.try_lock() else {
                continue;
            };
            let result = (|| -> Result<()> {
                if let Some(w) = &local.worker {
                    self.collect(id, &w.room, false)?;
                    self.idle(id, slot, &mut local)?;
                } else if cold < 2 && local.due.is_some_and(|at| at <= Instant::now()) {
                    cold += 1;
                    let _permit = take(&self.maintenance)?;
                    let r = self.record(id)?.ok_or(Failure::Unavailable)?;
                    if r.state == "active" {
                        let room = self.launch(&r, OpenMode::Resume, local.ticket.take())?;
                        let w = Worker {
                            room,
                            _permits: vec![],
                        };
                        self.collect(id, &w.room, true)?;
                        local.ticket = Some(w.room.unload(r.inc)?);
                    }
                    local.due = Some(Instant::now() + Duration::from_secs(60));
                }
                Ok(())
            })();
            if result == Err(Failure::Unavailable) {
                slot.held.store(true, Ordering::Release);
                slot.cancel.send_replace(());
            }
        }
        if self
            .stats
            .ticks
            .fetch_add(1, Ordering::Relaxed)
            .is_multiple_of(25)
            && self.measure().is_err()
        {
            self.full.store(true, Ordering::Release);
        }
    }
}
