use crate::leases::{CrossStore, Directory, OpenMode, Registry, Setup};
use crate::{Authenticator, Authorizer, Credential, Failure, Principal, auth::Policy};
use em_broker::Broker;
use std::{
    collections::HashSet,
    sync::{
        Arc, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, watch};

mod lane;
pub(crate) use lane::Ticket;
const TICK: Duration = Duration::from_millis(200);
const CAPACITY: usize = 64;

type Job = Box<dyn FnOnce(&mut State) + Send>;

/// A bounded queue, with one owner of the broker, admission records and policy.
#[derive(Clone)]
pub struct Room {
    id: Arc<str>,
    pub(crate) leased: bool,
    pub(crate) durable: bool,
    jobs: Arc<lane::Sender>,
}

#[derive(Clone)]
pub(crate) struct Access {
    pub key: Credential,
    pub principal: Principal,
    pub closed: Option<watch::Receiver<Option<Failure>>>,
}

struct Socket {
    key: Credential,
    principal: Principal,
    stop: watch::Sender<Option<Failure>>,
}

// The weak reference expires even if a caller drops its future between
// admission and dispatch. A queued commit owns the strong reference.
struct Pending {
    sender: String,
    id: Option<String>,
    live: Weak<()>,
}

pub(crate) struct State {
    pub broker: Broker,
    stop: bool,
    gate: Arc<AtomicUsize>,
    pub room: String,
    pub policy: Policy,
    pub registry: Option<Registry>,
    pub delivery: watch::Sender<()>,
    pub epoch: String,
    pub changes: watch::Sender<i64>,
    pending: Vec<Pending>,
    sockets: Vec<Socket>,
    origin: Duration,
    started: Duration,
    live: HashSet<(i64, i64)>,
}

impl State {
    #[cfg(test)]
    pub fn socket_count(&self) -> usize {
        self.sockets.iter().filter(|s| !s.stop.is_closed()).count()
    }

    pub fn now(&self) -> i64 {
        self.registry.as_ref().map_or_else(
            || (self.origin + em_clock::elapsed().saturating_sub(self.started)).as_secs() as i64,
            |r| r.now_ms / 1000,
        )
    }

    pub fn revision(&self) -> Result<i64, Failure> {
        let broker = self.broker.revision().map_err(|_| Failure::Unavailable)?;
        broker
            .checked_add(self.registry.as_ref().map_or(0, |r| r.revision))
            .ok_or(Failure::Unavailable)
    }

    pub(crate) fn cut_sources(
        &mut self,
    ) -> Result<
        (
            &crate::store::Tracker,
            &rusqlite::Connection,
            &rusqlite::Connection,
        ),
        Failure,
    > {
        self.sweep();
        if !self.pending.is_empty() {
            return Err(Failure::Conflict);
        }
        self.prepare(true)?;
        let reg = self.registry.as_ref().ok_or(Failure::Unavailable)?;
        let (m, b) = reg.backup_sources(&self.broker)?;
        Ok((
            reg.directory()?
                .tracker
                .as_ref()
                .ok_or(Failure::Unavailable)?,
            m,
            b,
        ))
    }
    pub(crate) fn catch_up(&mut self) -> Result<(), Failure> {
        self.prepare(true)?;
        self.update()
    }

    fn prepare(&mut self, tick: bool) -> Result<(), Failure> {
        if let Some(reg) = &mut self.registry {
            let was = reg.now_ms;
            reg.prepare(&self.broker, tick)?;
            if tick || was / 1000 != reg.now_ms / 1000 {
                self.delivery.send_replace(());
            }
        } else if tick {
            self.broker
                .tick(self.now(), |a, b| self.live.contains(&(a, b)))
                .map_err(|_| Failure::Unavailable)?;
        }
        Ok(())
    }

    fn update(&self) -> Result<(), Failure> {
        let next = self.revision()?;
        self.changes.send_if_modified(|rev| {
            let changed = *rev != next;
            *rev = next;
            if changed {
                self.delivery.send_replace(());
            }
            changed
        });
        Ok(())
    }

    fn sweep(&mut self) {
        self.sockets.retain(|s| {
            if s.stop.is_closed() {
                return false;
            }
            if let Err(reason) = self.policy.authenticate(&s.key).and_then(|p| {
                if *p == s.principal {
                    Ok(())
                } else {
                    Err(Failure::Denied)
                }
            }) {
                s.stop.send_replace(Some(reason));
                return false;
            }
            true
        });
        self.pending.retain(|entry| entry.live.strong_count() > 0);
    }

    pub(crate) fn invalidate(&mut self) {
        self.sweep();
        // HTTP waits must reauthorize even if no broker row changed.
        self.changes.send_modify(|_| {});
        self.delivery.send_replace(());
    }

    pub fn check(&self, access: &Access) -> Result<(), Failure> {
        if self.registry.as_ref().is_some_and(|r| !r.healthy()) {
            return Err(Failure::Unavailable);
        }
        if self.gate.load(Ordering::Acquire) != 0 {
            return Err(Failure::Denied);
        }
        if let Some(reason) = access.closed.as_ref().and_then(|s| *s.borrow()) {
            return Err(reason);
        }
        if self.policy.authenticate(&access.key)? != &access.principal {
            return Err(Failure::Denied);
        }
        Ok(())
    }

    fn attach(&mut self, access: &mut Access) -> Result<(), Failure> {
        self.check(access)?;
        let p = &access.principal;
        self.sweep();
        if p.host.as_ref().is_some_and(|h| !h.is_empty()) {
            self.sockets.retain(|s| {
                if s.principal.host == p.host && s.principal.account == p.account {
                    s.stop.send_replace(Some(Failure::Denied));
                    false
                } else {
                    true
                }
            });
        }
        let (stop, closed) = watch::channel(None);
        self.sockets.push(Socket {
            key: access.key.clone(),
            principal: p.clone(),
            stop,
        });
        access.closed = Some(closed);
        Ok(())
    }

    pub fn reserve(&mut self, sender: &str, id: Option<String>) -> Result<Arc<()>, Failure> {
        self.pending.retain(|p| p.live.strong_count() > 0);
        if self.pending.len() >= CAPACITY {
            return Err(Failure::RateLimited);
        }
        let live = Arc::new(());
        self.pending.push(Pending {
            sender: sender.into(),
            id,
            live: Arc::downgrade(&live),
        });
        Ok(live)
    }

    pub fn unsettled(&self, sender: &str, id: &str) -> bool {
        self.pending.iter().any(|p| {
            p.sender == sender
                && p.id.as_deref().is_none_or(|i| i == id)
                && p.live.strong_count() > 0
        })
    }
}

impl Room {
    /// Open one dedicated, journaled room. The caller controls the local
    /// directory and sibling activation manifest. On Unavailable (including
    /// restore_hold), keep the endpoint offline or serve Room::unavailable.
    pub fn open_durable(
        id: &str,
        path: &std::path::Path,
        mode: OpenMode,
        tokens: impl Authenticator,
        members: impl Authorizer,
    ) -> Result<Self, Failure> {
        Self::with_evidence(id, path, mode, tokens, members, crate::DenyAll)
    }
    pub fn with_evidence(
        id: &str,
        path: &std::path::Path,
        mode: OpenMode,
        tokens: impl Authenticator,
        members: impl Authorizer,
        evidence: impl crate::EvidencePolicy,
    ) -> Result<Self, Failure> {
        Self::valid(id)?;
        let dir = Directory::acquire(id, path, mode, Box::new(evidence))?;
        let broker = Broker::open(&path.join("em.db")).map_err(|_| Failure::Unavailable)?;
        dir.validate()?;
        Self::start_inner(
            id,
            broker,
            HashSet::new(),
            tokens,
            members,
            Some(Setup {
                path,
                adapter: CrossStore::Journal(Box::new(dir)),
            }),
        )
    }
    /// Last 256 worker events since activation. Persistent operator outcomes
    /// and proof digests are recorded separately in the metadata database.
    pub async fn recent_events(&self) -> Result<Vec<crate::AuditEvent>, Failure> {
        self.run(|s| Ok(s.registry.as_ref().ok_or(Failure::Denied)?.recent_events()))
            .await
    }

    /// Closed queue for a failed activation. No leases or credentials are served.
    pub fn unavailable(id: &str) -> Self {
        Self {
            id: id.into(),
            leased: true,
            durable: true,
            jobs: {
                let sender = lane::Sender::default();
                sender.lane.close();
                Arc::new(sender)
            },
        }
    }

    pub(crate) fn valid(id: &str) -> Result<(), Failure> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Failure::Denied);
        }
        Ok(())
    }

    /// Takes exclusive ownership of a dedicated, pre-provisioned preview store.
    /// The live set is supplied by the local fixture, never by an RPC.
    pub fn start(
        id: &str,
        broker: Broker,
        live: HashSet<(i64, i64)>,
        tokens: impl Authenticator,
        members: impl Authorizer,
    ) -> Result<Self, Failure> {
        Self::start_inner(id, broker, live, tokens, members, None)
    }

    pub(crate) fn start_inner(
        id: &str,
        broker: Broker,
        live: HashSet<(i64, i64)>,
        tokens: impl Authenticator,
        members: impl Authorizer,
        setup: Option<Setup<'_>>,
    ) -> Result<Self, Failure> {
        Self::valid(id)?;
        let durable = setup
            .as_ref()
            .is_some_and(|s| matches!(s.adapter, CrossStore::Journal(_)));
        let agents = broker
            .agents(&em_broker::Caller::Operator)
            .map_err(|_| Failure::Unavailable)?;
        if agents
            .as_array()
            .ok_or(Failure::Unavailable)?
            .iter()
            .any(|a| a["project"] != id)
        {
            return Err(if durable {
                Failure::Unavailable
            } else {
                Failure::Denied
            });
        }
        let leased = setup.is_some();
        let jobs = Arc::new(lane::Sender::default());
        let lane = jobs.lane.clone();
        let ticket = setup
            .as_ref()
            .and_then(|s| s.adapter.journal())
            .and_then(|d| d.ticket.clone());
        let mut registry = setup
            .map(|cfg| Registry::load(id, &broker, cfg))
            .transpose()?;
        if let Some(r) = &mut registry {
            r.gate = lane.gate.clone();
            if let Some(t) = &ticket {
                r.revision = r
                    .revision
                    .checked_add(t.revision)
                    .ok_or(Failure::Unavailable)?;
            }
        }
        let latest = broker.latest().map_err(|_| Failure::Unavailable)?;
        let rev = broker.revision().map_err(|_| Failure::Unavailable)?;
        let state = State {
            stop: false,
            gate: lane.gate.clone(),
            broker,
            registry,
            delivery: watch::channel(()).0,
            room: id.into(),
            policy: Policy {
                tokens: Box::new(tokens),
                members: Box::new(members),
            },
            live,
            epoch: ticket.map_or_else(|| em_protocol::new_id("epoch_"), |t| t.epoch),
            changes: watch::channel(rev).0,
            pending: Vec::new(),
            sockets: Vec::new(),
            origin: em_clock::wall().max(Duration::from_secs(latest.max(0) as u64)),
            started: em_clock::elapsed(),
        };
        *jobs.join.lock().unwrap() = Some(
            std::thread::Builder::new()
                .name("em-room".into())
                .spawn(move || lane.run(state))?,
        );
        Ok(Self {
            id: id.into(),
            leased,
            durable,
            jobs,
        })
    }

    // Enqueue at the call site. Polling a response future only waits for its
    // result, so pipelined requests enter the worker in wire order.
    pub(crate) fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut State) -> Result<T, Failure> + Send + 'static,
    ) -> impl Future<Output = Result<T, Failure>> + Send + 'static {
        let (reply, receive) = oneshot::channel();
        let queued = self.jobs.lane.send(
            Box::new(move |s| {
                // A backup, restore or suspension can hold the gate across
                // several writer barriers. Recheck queued data before opening
                // a transaction in the gaps between those barriers.
                if s.gate.load(Ordering::Acquire) != 0 {
                    let _ = reply.send(Err(Failure::Denied));
                    return;
                }
                let mut outcome = s.prepare(false).and_then(|_| f(s));
                if let Some(r) = &mut s.registry {
                    if let Err(err) = &outcome {
                        use crate::AuditKind;
                        match err {
                            Failure::Denied | Failure::Unauthenticated | Failure::StaleEpoch => {
                                r.event(AuditKind::Denied)
                            }
                            Failure::Conflict | Failure::NotApplied => r.event(AuditKind::Conflict),
                            Failure::RateLimited => r.event(AuditKind::RateLimited),
                            _ => {}
                        }
                    }
                    if r.finish(outcome.is_ok()).is_err() {
                        outcome = Err(Failure::Unavailable)
                    }
                    if r.durable() && matches!(outcome, Err(Failure::Unavailable)) {
                        r.fail();
                        for socket in s.sockets.drain(..) {
                            socket.stop.send_replace(Some(Failure::Unavailable));
                        }
                        s.invalidate();
                    }
                }
                // A refused send can still advance broker deadlines.
                let _ = reply.send(s.update().and(outcome));
            }),
            false,
        );
        async move {
            queued?;
            receive.await.map_err(|_| Failure::Unavailable)?
        }
    }

    pub(crate) async fn login(&self, room: &str, key: Credential) -> Result<Access, Failure> {
        if room != self.id.as_ref() {
            return Err(Failure::Denied);
        }
        self.run(move |s| {
            let principal = s.policy.authenticate(&key)?.clone();
            Ok(Access {
                key,
                principal,
                closed: None,
            })
        })
        .await
    }

    pub(crate) async fn attach(&self, mut access: Access) -> Result<Access, Failure> {
        self.run(move |s| {
            s.attach(&mut access)?;
            Ok(access)
        })
        .await
    }

    pub async fn revoke_credential(&self, key: Credential) -> Result<(), Failure> {
        self.priority(move |s| {
            s.policy.tokens.revoke(&key);
            s.invalidate();
            Ok(())
        })?
        .await
        .map_err(|_| Failure::Unavailable)?
    }

    pub async fn revoke_member(&self, account: String) -> Result<(), Failure> {
        self.priority(move |s| {
            s.policy.members.revoke(&account);
            s.invalidate();
            Ok(())
        })?
        .await
        .map_err(|_| Failure::Unavailable)?
    }
}
