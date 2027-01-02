//! Catalog-owned loopback rooms. File, catalog and worker operations run
//! off the async reactor. Each slot serializes its own lifecycle and loads.
mod audit;
mod budget;
mod catalog;
mod lifecycle;
mod recovery;
mod resident;
mod tracker;
pub use recovery::{OfflineRestore, RecoveryItem};
pub(crate) use tracker::Tracker;

use crate::{
    Authenticator, Authorizer, Credential, DenyAll, EvidencePolicy, Failure, HostScopes,
    Membership, OpenMode, Principal, Room, Tokens,
    leases::{CrossStore, Directory, Setup},
    room::Ticket,
};
use em_protocol::{new_id, sha};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use audit::Telemetry;
use budget::{Budget, Share};
use catalog::Record;
use resident::Resident;
type Result<T> = std::result::Result<T, Failure>;

/// Supplied by the embedder on every boot. Admin credentials are dedicated
/// and disjoint from host, operator, history and metrics credentials.
#[derive(Clone, Default)]
pub struct RoomPolicy {
    pub owner: String,
    pub administrators: HashMap<Credential, String>,
    pub tokens: Tokens,
    pub members: Membership,
    pub scopes: HashMap<Credential, HostScopes>,
    pub operators: HashMap<Credential, String>,
    pub evidence: Option<fn() -> Box<dyn EvidencePolicy>>,
    pub owner_may_decide: bool,
    pub decision_revision: u64,
}
impl Authenticator for RoomPolicy {
    fn resolve(&self, k: &Credential) -> Option<&Principal> {
        self.tokens.get(k)
    }
    fn host_scopes(&self, k: &Credential) -> HostScopes {
        self.scopes.get(k).copied().unwrap_or_default()
    }
    fn operator_subject(&self, k: &Credential) -> Option<&str> {
        self.operators.get(k).map(String::as_str)
    }
    fn revoke(&mut self, k: &Credential) {
        self.tokens.remove(k);
    }
}
struct Members(Membership, bool, u64);
impl Authorizer for Members {
    fn role(&self, a: &str) -> Option<crate::Role> {
        self.0.role(a)
    }
    fn owns_history(&self, a: &str, n: &str) -> bool {
        self.0.owns_history(a, n)
    }
    fn revoke(&mut self, a: &str) {
        self.0.revoke(a);
    }
    fn room_owner_may_decide(&self) -> bool {
        self.1
    }
    fn decision_revision(&self) -> u64 {
        self.2
    }
}

pub struct StorePolicy {
    pub provisioners: HashMap<Credential, String>,
    pub metrics: Credential,
    pub rooms: HashMap<String, RoomPolicy>,
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub workers: usize,
    pub per_owner: usize,
    pub idle: Duration,
    pub sockets: usize,
    /// Usage watermark measured across the store, with a 64 MiB recovery reserve.
    pub disk_bytes: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            workers: 16,
            per_owner: 4,
            idle: Duration::from_secs(60),
            sockets: 128,
            disk_bytes: 32 << 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Transition {
    Create,
    Suspend,
    Resume,
    Archive,
    Reopen,
    Delete,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub operation_id: String,
    pub expected_version: i64,
    pub action: Transition,
    /// The exact seal returned at archive time is required for deletion.
    pub inventory: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Receipt {
    pub room: String,
    pub incarnation: String,
    pub version: i64,
    pub state: String,
    pub inventory: Option<String>,
}
#[derive(Clone)]
pub enum Revocation {
    Member(String),
    Token(Credential),
}

pub trait RoomStore: Send + Sync {
    fn acquire(
        &self,
        credential: Credential,
        room: String,
        incarnation: String,
    ) -> impl Future<Output = Result<RoomPermit>> + Send;
    fn change(
        &self,
        credential: Credential,
        room: String,
        change: Change,
    ) -> impl Future<Output = Result<Receipt>> + Send;
    fn revoke(
        &self,
        credential: Credential,
        room: String,
        operation: String,
        version: i64,
        target: Revocation,
    ) -> impl Future<Output = Result<Receipt>> + Send;
}

/// Held until a request completes or a WebSocket is dropped.
pub struct RoomPermit {
    pub(crate) room: Room,
    pub(crate) cancel: watch::Receiver<()>,
    _socket: Vec<OwnedSemaphorePermit>,
    slot: Arc<Slot>,
    store: LocalRoomStore,
    account: String,
}
impl Drop for RoomPermit {
    fn drop(&mut self) {
        *self.slot.last.lock().unwrap() = Instant::now();
    }
}
struct Slot {
    local: Mutex<Resident>,
    last: Mutex<Instant>,
    waiters: Arc<Semaphore>,
    share: Share,
    cancel: watch::Sender<()>,
    held: AtomicBool,
}
impl Default for Slot {
    fn default() -> Self {
        Self {
            local: Mutex::default(),
            last: Mutex::new(Instant::now()),
            waiters: Arc::new(Semaphore::new(17)),
            share: Share::default(),
            cancel: watch::channel(()).0,
            held: AtomicBool::default(),
        }
    }
}

#[derive(Clone)]
pub struct LocalRoomStore(Arc<Inner>);
struct Inner {
    root: PathBuf,
    slots: HashMap<String, Arc<Slot>>,
    catalog: Arc<Mutex<Connection>>,
    recovery: Option<Credential>,
    identity: (u64, u64),
    policy: StorePolicy,
    limits: Limits,
    healthy: Arc<AtomicBool>,
    sockets: Arc<Semaphore>,
    loads: Arc<Semaphore>,
    controls: Arc<Semaphore>,
    workers: Arc<Semaphore>,
    owners: HashMap<String, Arc<Semaphore>>,
    maintenance: Arc<Semaphore>,
    budget: Budget,
    stats: Telemetry,
    full: AtomicBool,
    _lock: File,
}
impl Drop for Inner {
    fn drop(&mut self) {
        for slot in self.slots.values() {
            if let Some(worker) = slot
                .local
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .worker
                .take()
            {
                let _ = worker.room.join();
            }
        }
    }
}
fn take(sem: &Arc<Semaphore>) -> Result<OwnedSemaphorePermit> {
    sem.clone()
        .try_acquire_owned()
        .map_err(|_| Failure::RateLimited)
}

impl LocalRoomStore {
    pub fn open(root: &Path, mode: OpenMode, policy: StorePolicy, limits: Limits) -> Result<Self> {
        Self::configured(root, mode, policy, limits, None)
    }
    /// Dedicated local identity. Supply newly issued room credentials on
    /// reopen after a restore, before review and explicit resume.
    pub fn open_with_recovery(
        root: &Path,
        mode: OpenMode,
        policy: StorePolicy,
        limits: Limits,
        key: Credential,
    ) -> Result<Self> {
        Self::configured(root, mode, policy, limits, Some(key))
    }
    fn offline(
        root: &Path,
        mode: OpenMode,
        policy: StorePolicy,
        limits: Limits,
        key: Option<Credential>,
    ) -> Result<Inner> {
        if let Some(key) = key.as_ref()
            && (&policy.metrics == key
                || policy.provisioners.contains_key(key)
                || policy.rooms.values().any(|p| {
                    p.tokens.contains_key(key)
                        || p.administrators.contains_key(key)
                        || p.operators.contains_key(key)
                        || p.scopes.contains_key(key)
                }))
        {
            return Err(Failure::Denied);
        }
        let root = std::path::absolute(root)?;
        let mut inner = Inner::open(
            &root
                .parent()
                .ok_or(Failure::Unavailable)?
                .canonicalize()?
                .join(root.file_name().ok_or(Failure::Unavailable)?),
            mode,
            policy,
            limits,
        )?;
        inner.recovery = key;
        inner.remember_policy()?;
        Ok(inner)
    }
    // A queue-capacity fixture needs every data slot. Normal periodic audit
    // collection takes a data slot of its own, even if the sample times out.
    #[cfg(test)]
    pub(crate) fn without_maintenance(root: &Path, policy: StorePolicy) -> Result<Self> {
        let inner = Self::offline(root, OpenMode::CreateNew, policy, Limits::default(), None)?;
        inner.recover()?;
        inner.measure()?;
        Ok(Self(Arc::new(inner)))
    }
    fn configured(
        root: &Path,
        mode: OpenMode,
        policy: StorePolicy,
        limits: Limits,
        key: Option<Credential>,
    ) -> Result<Self> {
        let inner = Self::offline(root, mode, policy, limits, key)?;
        inner.recover()?;
        inner.measure()?;
        let store = Self(Arc::new(inner));
        let weak = Arc::downgrade(&store.0);
        std::thread::Builder::new()
            .name("em-maintenance".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(200));
                    let Some(inner) = weak.upgrade() else { break };
                    inner.maintain();
                }
            })?;
        let weak = Arc::downgrade(&store.0);
        std::thread::Builder::new()
            .name("em-audit".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(100));
                    let Some(inner) = weak.upgrade() else { break };
                    if inner.export().is_err() {
                        inner.stats.sink_errors.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })?;
        Ok(store)
    }
    pub(crate) fn sockets(&self) -> Arc<Semaphore> {
        self.0.sockets.clone()
    }
    pub async fn ready(&self) -> Result<()> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            store.0.db(|db| {
                db.query_row("SELECT COUNT(*) FROM rooms", [], |_| Ok(()))?;
                Ok(())
            })
        })
        .await
        .map_err(|_| Failure::Unavailable)?
    }
    async fn control(
        &self,
        run: impl FnOnce(&Inner) -> Result<Receipt> + Send + 'static,
    ) -> Result<Receipt> {
        let permit = take(&self.0.controls)?;
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            run(&store.0)
        })
        .await
        .map_err(|_| Failure::Unavailable)?
    }
    /// Local only. Source must be offline and free of live leases or pending operations.
    pub async fn import(
        &self,
        key: Credential,
        id: String,
        operation: String,
        source: PathBuf,
    ) -> Result<Receipt> {
        self.control(move |inner| {
            let source = std::path::absolute(source)?;
            let source = source
                .parent()
                .ok_or(Failure::Denied)?
                .canonicalize()?
                .join(source.file_name().ok_or(Failure::Denied)?);
            inner.transition(
                &key,
                &id,
                &operation,
                0,
                "import",
                Some(source.to_str().ok_or(Failure::Denied)?),
            )
        })
        .await
    }
}

impl RoomStore for LocalRoomStore {
    async fn acquire(&self, key: Credential, id: String, inc: String) -> Result<RoomPermit> {
        let slot = self.0.slot(&id)?;
        if !self.0.healthy.load(Ordering::Acquire) {
            return Err(Failure::Unavailable);
        }
        let wait = take(&slot.waiters)?;
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let _wait = wait;
            let i = &store.0;
            let account = i.authorize(&id, &key)?;
            let socket = slot.share.socket(&account)?;
            let mut local = slot.local.lock().unwrap();
            let record = i.record(&id)?.ok_or(Failure::Denied)?;
            if record.inc != inc {
                return Err(Failure::StaleEpoch);
            }
            if slot.held.load(Ordering::Acquire) {
                return Err(Failure::Unavailable);
            }
            if record.state != "active" {
                return Err(Failure::Denied);
            }
            i.authorize(&id, &key)?;
            let room = i.load(&record, &mut local)?.clone();
            let cancel = slot.cancel.subscribe();
            drop(local);
            Ok(RoomPermit {
                room,
                cancel,
                _socket: socket,
                slot,
                store,
                account,
            })
        })
        .await
        .map_err(|_| Failure::Unavailable)?
    }
    async fn change(&self, key: Credential, id: String, c: Change) -> Result<Receipt> {
        let method = match c.action {
            Transition::Create => "create",
            Transition::Suspend => "suspend",
            Transition::Resume => "resume",
            Transition::Archive => "archive",
            Transition::Reopen => "reopen",
            Transition::Delete => "delete",
        };
        self.control(move |i| {
            i.transition(
                &key,
                &id,
                &c.operation_id,
                c.expected_version,
                method,
                c.inventory.as_deref(),
            )
        })
        .await
    }
    async fn revoke(
        &self,
        key: Credential,
        id: String,
        operation: String,
        version: i64,
        target: Revocation,
    ) -> Result<Receipt> {
        let (method, target) = match target {
            Revocation::Member(a) => ("member", a),
            Revocation::Token(k) => ("token", k.0),
        };
        self.control(move |i| i.transition(&key, &id, &operation, version, method, Some(&target)))
            .await
    }
}
