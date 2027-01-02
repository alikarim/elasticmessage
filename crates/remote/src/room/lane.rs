//! Both queues feed the same writer. An outstanding barrier closes data
//! admission even while the previous job is inside a proof provider.
use super::*;
use std::{
    collections::VecDeque,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread::JoinHandle,
};

#[derive(Default)]
struct Queues {
    data: VecDeque<Job>,
    control: VecDeque<Job>,
    stopped: bool,
}

#[derive(Default)]
pub(super) struct Lane {
    queues: Mutex<Queues>,
    wake: Condvar,
    pub gate: Arc<AtomicUsize>,
}

#[derive(Default)]
pub(super) struct Sender {
    pub lane: Arc<Lane>,
    pub join: Mutex<Option<JoinHandle<()>>>,
}
impl Drop for Sender {
    fn drop(&mut self) {
        self.lane.close();
    }
}

impl Lane {
    pub fn close(&self) {
        let mut q = self.queues.lock().unwrap();
        q.stopped = true;
        let jobs = (std::mem::take(&mut q.control), std::mem::take(&mut q.data));
        self.wake.notify_one();
        drop(q);
        drop(jobs);
    }
    pub fn send(&self, job: Job, priority: bool) -> Result<(), Failure> {
        let mut q = self.queues.lock().unwrap();
        if q.stopped {
            return Err(Failure::Unavailable);
        }
        if priority {
            if q.control.len() >= CAPACITY {
                return Err(Failure::RateLimited);
            }
            self.gate.fetch_add(1, Ordering::AcqRel);
            q.control.push_back(job);
        } else {
            if self.gate.load(Ordering::Acquire) != 0 {
                return Err(Failure::Denied);
            }
            if q.data.len() >= CAPACITY {
                return Err(Failure::RateLimited);
            }
            q.data.push_back(job);
        }
        self.wake.notify_one();
        Ok(())
    }
    pub fn run(&self, mut s: State) {
        struct Shutdown<'a>(&'a Lane);
        impl Drop for Shutdown<'_> {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let _end = Shutdown(self);
        let mut tick = Instant::now();
        let mut q = self.queues.lock().unwrap();
        loop {
            if q.stopped {
                break;
            }
            if let Some(job) = q.control.pop_front() {
                drop(q);
                job(&mut s);
            } else if Instant::now() >= tick {
                drop(q);
                s.sweep();
                let now = s.now();
                s.broker.show(em_clock::wall().as_secs() as i64 - now);
                if s.prepare(true).is_err() || s.update().is_err() {
                    break;
                }
                tick = Instant::now() + TICK;
            } else if let Some(job) = q.data.pop_front() {
                drop(q);
                job(&mut s);
            } else {
                q = self
                    .wake
                    .wait_timeout(q, tick.saturating_duration_since(Instant::now()))
                    .unwrap()
                    .0;
                continue;
            }
            if s.stop {
                break;
            }
            q = self.queues.lock().unwrap();
        }
    }
}

#[derive(Clone)]
pub(crate) struct Ticket {
    pub epoch: String,
    pub revision: i64,
    pub anchor: i64,
    pub boot: String,
    pub incarnation: String,
}

impl Room {
    pub(super) fn priority<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut State) -> Result<T, Failure> + Send + 'static,
    ) -> Result<oneshot::Receiver<Result<T, Failure>>, Failure> {
        let (tx, rx) = oneshot::channel();
        let gate = self.jobs.lane.gate.clone();
        self.jobs.lane.send(
            Box::new(move |s| {
                let result = f(s);
                gate.fetch_sub(1, Ordering::AcqRel);
                let _ = tx.send(result);
            }),
            true,
        )?;
        Ok(rx)
    }
    pub(crate) fn barrier<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut State) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        let gate = self.jobs.lane.gate.clone();
        self.jobs.lane.send(
            Box::new(move |s| {
                let result = f(s);
                gate.fetch_sub(1, Ordering::AcqRel);
                let _ = send.send(result);
            }),
            true,
        )?;
        recv.recv().map_err(|_| Failure::Unavailable)?
    }
    pub(crate) fn join(&self) -> Result<(), Failure> {
        self.jobs.lane.close();
        if let Some(j) = self.jobs.join.lock().unwrap().take() {
            j.join().map_err(|_| Failure::Unavailable)?;
        }
        Ok(())
    }
    pub(crate) fn queued(&self) -> usize {
        self.jobs.lane.queues.lock().unwrap().data.len()
    }
    pub(crate) fn unload(&self, incarnation: String) -> Result<Ticket, Failure> {
        {
            let q = self.jobs.lane.queues.lock().unwrap();
            if Arc::strong_count(&self.jobs) != 1 || !q.data.is_empty() || !q.control.is_empty() {
                return Err(Failure::RateLimited);
            }
        }
        // The barrier itself runs after any already executing closure. The
        // scoped owner holds the slot mutex until the worker joins.
        let ticket = self.barrier(move |s| {
            s.sweep();
            if !s.pending.is_empty()
                || !s.sockets.is_empty()
                || s.changes.receiver_count() != 0
                || s.delivery.receiver_count() != 0
            {
                return Err(Failure::RateLimited);
            }
            s.prepare(true)?;
            let reg = s.registry.as_ref().ok_or(Failure::Unavailable)?;
            if reg.pinned()? {
                return Err(Failure::RateLimited);
            }
            let t = Ticket {
                epoch: s.epoch.clone(),
                revision: s.revision()?,
                anchor: reg.now_ms,
                boot: em_clock::boot(),
                incarnation,
            };
            s.stop = true;

            Ok(t)
        })?;
        self.join()?;
        Ok(ticket)
    }

    pub(crate) fn suspend(&self) -> Result<(), Failure> {
        self.barrier(|s| {
            for socket in s.sockets.drain(..) {
                socket.stop.send_replace(Some(Failure::Denied));
            }
            s.invalidate();
            s.prepare(false)?;
            let r = s.registry.as_mut().ok_or(Failure::Unavailable)?;
            r.suspend(&s.broker)?;
            r.finish(true)
        })
    }
}

impl Room {
    pub(crate) fn block(&self) {
        self.jobs.lane.gate.fetch_add(1, Ordering::AcqRel);
    }
    pub(crate) fn unblock(&self) {
        self.jobs.lane.gate.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Room {
    // Telemetry runs on the writer, without closing admission or starting a
    // broker tick. Drop a delayed sample rather than block the control lane.
    pub(crate) fn sample<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut State) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.jobs.lane.send(
            Box::new(move |s| {
                let _ = tx.send(f(s));
            }),
            false,
        )?;
        rx.recv_timeout(Duration::from_millis(50))
            .map_err(|e| match e {
                std::sync::mpsc::RecvTimeoutError::Timeout => Failure::RateLimited,
                _ => Failure::Unavailable,
            })?
    }
}
