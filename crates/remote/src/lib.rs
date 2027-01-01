//! Single-room, loopback-only transport preview. The caller provisions a
//! dedicated broker and identities. No Unix peer or remote session discovery.
mod agent;
mod auth;
mod leases;
mod room;
mod rpc;
mod transport;

pub use auth::{
    Authenticator, Authorizer, Credential, HostScopes, Membership, Principal, Role, Tokens,
};
pub use room::Room;
pub use tokio_rustls::rustls;
pub use transport::serve;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unauthenticated,
    Denied,
    StaleEpoch,
    TooLarge,
    RateLimited,
    Unavailable,
}

#[cfg(test)]
mod tests;
