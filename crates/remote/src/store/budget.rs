use super::*;
use crate::rpc::{MAX_REPLY, MAX_REQUEST};

pub(super) fn fit(l: &mut Limits) -> Result<()> {
    // SAFETY: the pointer is a writable rlimit for the duration of getrlimit.
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) } != 0 {
        return Err(Failure::Unavailable);
    }
    let used = fs::read_dir("/dev/fd")?.count();
    let free = (lim.rlim_cur as usize).saturating_sub(used + 64 + 2 * 16);
    l.sockets = l.sockets.min(128).min(free / 2);
    l.workers = l.workers.min(16).min((free - l.sockets) / 16);
    l.per_owner = l.per_owner.min(l.workers);
    if l.sockets < 2 || l.workers == 0 || l.per_owner == 0 || l.disk_bytes < 128 << 20 {
        return Err(Failure::Unavailable);
    }
    Ok(())
}

struct Bucket {
    at: Instant,
    credit: f64,
}
impl Bucket {
    fn spend(&mut self, cap: f64) -> Result<()> {
        let now = Instant::now();
        self.credit = (self.credit + now.duration_since(self.at).as_secs_f64() * cap).min(cap);
        self.at = now;
        if self.credit < 1.0 {
            return Err(Failure::RateLimited);
        }
        self.credit -= 1.0;
        Ok(())
    }
}
struct Account {
    sockets: Arc<Semaphore>,
    bucket: Bucket,
}
pub(super) struct Share {
    accounts: Mutex<HashMap<String, Account>>,
    sockets: Arc<Semaphore>,
    waits: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
}
impl Default for Share {
    fn default() -> Self {
        Self {
            accounts: Default::default(),
            sockets: Arc::new(Semaphore::new(32)),
            waits: Arc::new(Semaphore::new(16)),
            bytes: Arc::new(Semaphore::new(8 << 20)),
        }
    }
}
impl Share {
    pub fn socket(&self, account: &str) -> Result<Vec<OwnedSemaphorePermit>> {
        let mut map = self.accounts.lock().unwrap();
        if map.len() >= 256 && !map.contains_key(account) {
            map.retain(|_, v| {
                v.sockets.available_permits() != 8
                    || v.bucket.at.elapsed() < Duration::from_secs(60)
            });
            if map.len() >= 256 {
                return Err(Failure::RateLimited);
            }
        }
        let a = map.entry(account.into()).or_insert_with(|| Account {
            sockets: Arc::new(Semaphore::new(8)),
            bucket: Bucket {
                at: Instant::now(),
                credit: 128.0,
            },
        });
        Ok(vec![take(&self.sockets)?, take(&a.sockets)?])
    }
}
pub(super) struct Budget {
    calls: Arc<Semaphore>,
    pub bytes: Arc<Semaphore>,
    bucket: Mutex<Bucket>,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            calls: Arc::new(Semaphore::new(256)),
            bytes: Arc::new(Semaphore::new(64 << 20)),
            bucket: Mutex::new(Bucket {
                at: Instant::now(),
                credit: 2048.0,
            }),
        }
    }
}
fn bytes(s: &Arc<Semaphore>, size: usize) -> Result<OwnedSemaphorePermit> {
    s.clone()
        .try_acquire_many_owned(size as u32)
        .map_err(|_| Failure::RateLimited)
}
impl RoomPermit {
    pub(crate) fn reserve(&self, size: usize) -> Result<Vec<OwnedSemaphorePermit>> {
        let share = &self.slot.share;
        let i = &self.store.0;
        if !i.healthy.load(Ordering::Acquire)
            || self.slot.held.load(Ordering::Acquire)
            || self.cancel.has_changed().unwrap_or(true)
        {
            return Err(Failure::Unavailable);
        }
        Ok(vec![
            bytes(&share.bytes, size)?,
            bytes(&i.budget.bytes, size)?,
        ])
    }
    pub(crate) fn call(&self, data: &[u8]) -> Result<Vec<OwnedSemaphorePermit>> {
        let i = &self.store.0;
        let share = &self.slot.share;
        let frame = serde_json::from_slice::<Value>(data).ok();
        let method = frame
            .as_ref()
            .and_then(|v| v["method"].as_str())
            .unwrap_or("");
        let stop = matches!(method, "session.end" | "session.evict");
        if !stop
            && (i.full.load(Ordering::Acquire) || i.stats.lag.load(Ordering::Relaxed) >= 61440)
            && !matches!(
                method,
                "messages.list"
                    | "participants.list"
                    | "client.receipt"
                    | "requests.list"
                    | "request.inspect"
            )
        {
            return Err(Failure::RateLimited);
        }
        let mut permits = self.reserve(MAX_REPLY)?;
        if !stop {
            share
                .accounts
                .lock()
                .unwrap()
                .get_mut(&self.account)
                .ok_or(Failure::Denied)?
                .bucket
                .spend(128.0)?;
            i.budget.bucket.lock().unwrap().spend(2048.0)?;
            permits.push(take(&i.budget.calls)?);
        }
        if matches!(method, "changes.wait" | "delivery.wait") {
            permits.push(take(&share.waits)?);
        }
        Ok(permits)
    }
    pub(crate) fn incoming(&self) -> Result<Vec<OwnedSemaphorePermit>> {
        self.reserve(MAX_REQUEST)
    }
    pub(crate) fn reject(&self, e: Failure) {
        self.store.reject(e);
    }
}
impl Inner {
    pub(super) fn measure(&self) -> Result<()> {
        fn size(root: &Path, depth: u8) -> Result<u64> {
            let mut total = 0u64;
            for item in fs::read_dir(root)? {
                let p = item?.path();
                let Ok(m) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if m.is_file() {
                    total = total.saturating_add(m.len());
                }
                if m.is_dir() && depth > 0 {
                    total = total.saturating_add(size(&p, depth - 1)?);
                }
            }
            Ok(total)
        }
        let used = size(&self.root, 2)?;
        self.full.store(
            used > self.limits.disk_bytes - (64 << 20),
            Ordering::Release,
        );
        Ok(())
    }
}
