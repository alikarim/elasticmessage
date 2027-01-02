//! Managed room clients. Transport errors deliberately exclude wire text.
mod supervision;
pub use supervision::{LaunchHost, Supervisor};
mod journal;
mod profile;
mod socket;
mod sync;
mod tls;
mod wire;
pub use journal::History;
pub use profile::{Credential, Mode, Profile, Profiles};
use serde_json::{Value, json};
pub use socket::Socket;
use std::{
    fmt,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
pub use sync::{Cursor, Fence, Snapshot};

const REQUEST: usize = 256 * 1024;
const REPLY: usize = 512 * 1024;
const DEADLINE: Duration = Duration::from_secs(5);
const MAX_ID: u64 = (1 << 53) - 1;
fn cut(_name: &str) {
    #[cfg(test)]
    if std::env::var("EM_CLIENT_TEST_CUT").as_deref() == Ok(_name) {
        std::process::exit(86)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Profile,
    Exists,
    Binding,
    Credential,
    Tls,
    Network,
    Policy,
    Protocol,
    TooLarge,
    Busy,
    Unavailable,
    Denied,
    Stale,
    Conflict,
    NotApplied,
    Rejected,
    Storage,
    Pending,
    LostLaunch,
    Replace,
    Quiescence,
    Unsettled,
    Changed,
}
impl Error {
    pub fn label(self) -> &'static str {
        match self {
            Self::Profile => "invalid remote profile or endpoint",
            Self::Exists => "profile already exists, choose another alias",
            Self::Binding => "room, endpoint or credential binding changed",
            Self::Credential => "invalid or expired credential",
            Self::Tls => "TLS verification or handshake failed",
            Self::Network => "remote connection interrupted",
            Self::Policy => "socket closed by server policy",
            Self::Protocol => "invalid or incompatible remote reply",
            Self::TooLarge => "remote size limit exceeded",
            Self::Busy => "capacity exhausted, try later",
            Self::Unavailable => "remote store unavailable",
            Self::Denied => "remote permission denied",
            Self::Stale => "stale session",
            Self::Conflict => "conflicting operation",
            Self::NotApplied => "operation was not applied",
            Self::Rejected => "broker refused this request",
            Self::Storage => "private storage unavailable or invalid",
            Self::LostLaunch => {
                "open outcome unknown after launch loss. Hold for expiry or operator eviction. No open was replayed"
            }
            Self::Quiescence => "previous launch or process group may still be active",
            Self::Replace => {
                "lease lost. Inspect pending work and use --replace for check-first recovery"
            }
            Self::Pending => "unresolved send, check pending before sending again",
            Self::Unsettled => "send still in progress, check its receipt later",
            Self::Changed => "room changed during sync, refresh required",
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}

/// Synchronous CLI entry point. Async SDK users supply their own Tokio runtime.
pub fn block_on<T>(job: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Network)?
        .block_on(job)
}
pub struct Remote {
    profile: Profile,
    credential: Credential,
    connector: tokio_rustls::TlsConnector,
    next: AtomicU64,
    request: usize,
    reply: usize,
    flight: usize,
    read: bool,
}
impl Remote {
    pub async fn connect(profile: Profile, credential: Credential) -> Result<Self> {
        let connector = tls::config(&profile)?;
        let mut r = Self {
            profile,
            credential,
            connector,
            next: AtomicU64::new(1),
            request: REQUEST,
            reply: REPLY,
            flight: 8,
            read: false,
        };
        let caps = r.http(None).await?;
        let has = |key: &str, method: &str| {
            caps[key]
                .as_array()
                .is_some_and(|a| a.iter().any(|m| m == method))
        };
        if caps["v"] != em_protocol::VERSION
            || caps["managed"] != true
            || caps["incarnation_header"] != "X-EM-Incarnation"
            || caps["operation_id"] != true
            || !has("auth", "bearer")
            || caps["presence_ttl_s"] != 20
            || caps["eviction_ttl_s"] != 300
            || ["changes.wait", "participants.list", "messages.list"]
                .iter()
                .any(|m| !has("methods", m))
        {
            return Err(Error::Protocol);
        }
        let limit = |k: &str, max: usize| {
            caps[k]
                .as_u64()
                .filter(|n| *n > 0)
                .map(|n| n.min(max as u64) as usize)
                .ok_or(Error::Protocol)
        };
        r.request = limit("max_frame_bytes", REQUEST)?;
        r.reply = limit("max_reply_bytes", REPLY)?;
        r.flight = limit("max_in_flight", 8)?;
        if matches!(r.profile.mode, Mode::Agent { .. })
            && (caps["request_summaries"] != true
                || [
                    "session.open",
                    "session.end",
                    "session.state",
                    "session.ref",
                    "host.heartbeat",
                    "delivery.take",
                    "delivery.wait",
                    "delivery.confirm",
                    "delivery.release",
                    "request.checked",
                    "requests.list",
                    "message.send",
                ]
                .iter()
                .any(|m| !has("methods", m)))
        {
            return Err(Error::Protocol);
        }
        if let Mode::History(_) = r.profile.mode {
            if !has("methods", "client.receipt") || !has("methods", "message.send") {
                return Err(Error::Protocol);
            }
            r.receipt(&em_protocol::new_id("msg_")).await?;
        }
        match r.rpc("changes.wait", json!({})).await {
            Ok(c) => {
                Cursor::parse(&c)?;
                r.read = true
            }
            Err(Error::Denied) if matches!(r.profile.mode, Mode::History(_)) => (),
            Err(e) => return Err(e),
        }
        Ok(r)
    }
    pub fn save(&self, profiles: &Profiles, alias: &str) -> Result<()> {
        profiles.save(alias, self.profile.clone(), &self.credential)
    }
    pub fn readable(&self) -> bool {
        self.read
    }
    pub fn profile(&self) -> &Profile {
        &self.profile
    }
    async fn rpc(&self, method: &str, p: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.http(Some((id, wire::frame(id, method, p, self.request)?)))
            .await
    }
}
