//! One policy belongs to exactly one room. Only the room thread can mutate it.
use crate::Failure;
use std::{collections::HashMap, time::Duration};

/// Digest of an opaque, high-entropy bearer. Keep the secret out of queues and logs.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Credential(String);

impl Credential {
    pub fn bearer(secret: &str) -> Result<Self, Failure> {
        if secret.is_empty()
            || secret.len() > 4096
            || !secret.bytes().all(|b| b.is_ascii_graphic() && b != b',')
        {
            return Err(Failure::Unauthenticated);
        }
        Ok(Self(em_protocol::sha(secret.as_bytes())))
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct Principal {
    pub account: String,
    pub host: Option<String>,
    pub history: Option<String>,
    pub read: bool,
    pub send: bool,
    /// Absolute time since the Unix epoch.
    pub expires: Duration,
}

/// A known host alone confers neither supervision nor room administration.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub struct HostScopes {
    pub supervise: bool,
    pub admin: bool,
}

pub trait Authenticator: Send + 'static {
    fn resolve(&self, credential: &Credential) -> Option<&Principal>;
    fn host_scopes(&self, _credential: &Credential) -> HostScopes {
        HostScopes::default()
    }
    fn revoke(&mut self, credential: &Credential);
}

pub type Tokens = HashMap<Credential, Principal>;

impl Authenticator for Tokens {
    fn resolve(&self, credential: &Credential) -> Option<&Principal> {
        self.get(credential)
    }
    fn revoke(&mut self, credential: &Credential) {
        self.remove(credential);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Owner,
    Member,
    Observer,
}

pub trait Authorizer: Send + 'static {
    fn role(&self, account: &str) -> Option<Role>;
    fn owns_history(&self, account: &str, name: &str) -> bool;
    fn revoke(&mut self, account: &str);
}

#[derive(Default)]
pub struct Membership {
    pub roles: HashMap<String, Role>,
    pub history_owners: HashMap<String, String>,
}

impl Authorizer for Membership {
    fn role(&self, account: &str) -> Option<Role> {
        self.roles.get(account).copied()
    }
    fn owns_history(&self, account: &str, name: &str) -> bool {
        self.history_owners
            .get(name)
            .is_some_and(|owner| owner == account)
    }
    fn revoke(&mut self, account: &str) {
        self.roles.remove(account);
    }
}

pub(crate) struct Policy {
    pub tokens: Box<dyn Authenticator>,
    pub members: Box<dyn Authorizer>,
}

impl Policy {
    pub fn authenticate(&self, key: &Credential) -> Result<&Principal, Failure> {
        let principal = self
            .tokens
            .resolve(key)
            .filter(|p| p.expires > em_clock::wall() && !p.account.is_empty())
            .ok_or(Failure::Unauthenticated)?;
        self.members
            .role(&principal.account)
            .ok_or(Failure::Denied)?;
        Ok(principal)
    }

    pub fn sender<'a>(&self, p: &'a Principal) -> Result<&'a str, Failure> {
        let name = p.history.as_deref().ok_or(Failure::Denied)?;
        if p.send
            && matches!(
                self.members.role(&p.account),
                Some(Role::Owner | Role::Member)
            )
            && self.members.owns_history(&p.account, name)
        {
            Ok(name)
        } else {
            Err(Failure::Denied)
        }
    }
}
