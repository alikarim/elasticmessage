//! Managed and standalone loopback-only transport preview. The caller provisions a
//! dedicated broker and identities. No Unix peer or remote session discovery.
mod agent;
mod auth;
mod leases;
mod room;
mod rpc;
mod store;
pub use store::{
    Change, Limits, LocalRoomStore, OfflineRestore, Receipt, RecoveryItem, Revocation, RoomPermit,
    RoomPolicy, RoomStore, StorePolicy, Transition,
};
mod transport;

pub use auth::{
    Authenticator, Authorizer, Credential, DenyAll, EvidencePolicy, HostScopes, Membership,
    Principal, RetryContext, RetryProof, Role, Tokens,
};
pub use leases::{AuditEvent, AuditKind, OpenMode};
pub use room::Room;
pub use tokio_rustls::rustls;
pub use transport::{serve, serve_store};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unauthenticated,
    Denied,
    Conflict,
    NotApplied,
    StaleEpoch,
    TooLarge,
    RateLimited,
    Unavailable,
}

#[cfg(test)]
mod tests;
