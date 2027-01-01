use crate::{Authenticator, Authorizer, Credential, Failure, Principal, auth::Policy};
use em_broker::Broker;
use std::{
    collections::HashSet,
    sync::{Arc, Weak, mpsc},
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, watch};

const TICK: Duration = Duration::from_millis(200);
const CAPACITY: usize = 64;

type Job = Box<dyn FnOnce(&mut State) + Send>;

/// A bounded queue, with one owner of the broker, admission records and policy.
#[derive(Clone)]
pub struct Room {
    id: Arc<str>,
    jobs: mpsc::SyncSender<Job>,
}

#[derive(Clone)]
pub(crate) struct Access {
    key: Credential,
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
    pub room: String,
    pub policy: Policy,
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
        (self.origin + em_clock::elapsed().saturating_sub(self.started)).as_secs() as i64
    }

    fn update(&self) -> Result<(), Failure> {
        let next = self.broker.revision().map_err(|_| Failure::Unavailable)?;
        self.changes.send_if_modified(|rev| {
            let changed = *rev != next;
            *rev = next;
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

    fn invalidate(&mut self) {
        self.sweep();
        // HTTP waits must reauthorize even if no broker row changed.
        self.changes.send_modify(|_| {});
    }

    fn run(mut self, jobs: mpsc::Receiver<Job>) {
        let mut tick = Instant::now();
        loop {
            if Instant::now() >= tick {
                self.sweep();
                let now = self.now();
                self.broker.show(em_clock::wall().as_secs() as i64 - now);
                if self
                    .broker
                    .tick(now, |a, b| self.live.contains(&(a, b)))
                    .is_err()
                    || self.update().is_err()
                {
                    break;
                }
                tick = Instant::now() + TICK;
            }
            match jobs.recv_timeout(tick.saturating_duration_since(Instant::now())) {
                Ok(job) => job(&mut self),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    pub fn check(&self, access: &Access) -> Result<(), Failure> {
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
    /// Takes exclusive ownership of a dedicated, pre-provisioned preview store.
    /// The live set is supplied by the local fixture, never by an RPC.
    pub fn start(
        id: &str,
        broker: Broker,
        live: HashSet<(i64, i64)>,
        tokens: impl Authenticator,
        members: impl Authorizer,
    ) -> Result<Self, Failure> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Failure::Denied);
        }
        let agents = broker
            .agents(&em_broker::Caller::Operator)
            .map_err(|_| Failure::Unavailable)?;
        if agents
            .as_array()
            .ok_or(Failure::Unavailable)?
            .iter()
            .any(|a| a["project"] != id)
        {
            return Err(Failure::Denied);
        }
        let latest = broker.latest().map_err(|_| Failure::Unavailable)?;
        let rev = broker.revision().map_err(|_| Failure::Unavailable)?;
        let state = State {
            broker,
            room: id.into(),
            policy: Policy {
                tokens: Box::new(tokens),
                members: Box::new(members),
            },
            live,
            epoch: em_protocol::new_id("epoch_"),
            changes: watch::channel(rev).0,
            pending: Vec::new(),
            sockets: Vec::new(),
            origin: em_clock::wall().max(Duration::from_secs(latest.max(0) as u64)),
            started: em_clock::elapsed(),
        };
        let (jobs, receive) = mpsc::sync_channel(CAPACITY);
        std::thread::Builder::new()
            .name("em-room".into())
            .spawn(move || state.run(receive))
            .map_err(|_| Failure::Unavailable)?;
        Ok(Self {
            id: id.into(),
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
        let queued = self
            .jobs
            .try_send(Box::new(move |s| {
                let outcome = f(s);
                // A refused send can still advance broker deadlines.
                let _ = reply.send(s.update().and(outcome));
            }))
            .map_err(|e| match e {
                mpsc::TrySendError::Full(_) => Failure::RateLimited,
                mpsc::TrySendError::Disconnected(_) => Failure::Unavailable,
            });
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
        self.run(move |s| {
            s.policy.tokens.revoke(&key);
            s.invalidate();
            Ok(())
        })
        .await
    }

    pub async fn revoke_member(&self, account: String) -> Result<(), Failure> {
        self.run(move |s| {
            s.policy.members.revoke(&account);
            s.invalidate();
            Ok(())
        })
        .await
    }
}
