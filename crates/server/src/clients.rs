//! Optional local client calls. Approval belongs to one direct process
//! and project, never to the name, a descendant, or an on-disk route.
use super::{State, hung_up, peer, read};
use em_broker::{Broker, Caller};
use em_protocol::{Refusal, new_id, refuse};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    os::unix::net::UnixStream,
    sync::{Arc, Weak},
    time::Duration,
};

type Result<T> = std::result::Result<T, Refusal>;
type Process = (i64, i64);
const WINDOW: Duration = Duration::from_secs(60);
const MAX_PENDING: usize = 8;
const MAX_GRANTS: usize = 128;
const PAGE: usize = 64;

fn unsafe_display(c: char) -> bool {
    c.is_control()
        || matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Scope {
    name: String,
    project: String,
}

impl Scope {
    fn parse(p: Value) -> Result<Self> {
        let scope: Self = read(p)?;
        let path = &scope.project;
        if path.len() > 4096
            || !path.starts_with('/')
            || path.chars().any(unsafe_display)
            || (path != "/" && path[1..].split('/').any(|s| matches!(s, "" | "." | "..")))
        {
            return refuse("invalid", "use an absolute canonical project path");
        }
        Ok(scope)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    scope: Value,
    id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    request: String,
}

struct Pending {
    process: Process,
    scope: Scope,
    socket: Weak<UnixStream>,
    expires: Duration,
    request: String,
}
struct Grant {
    process: Process,
    scope: Scope,
}
// A socket tied to a revoked grant does not become valid on reapproval.
#[derive(Default)]
pub(super) struct Link {
    grant: Weak<Grant>,
}
#[derive(Default)]
pub(super) struct Clients {
    pending: Vec<Pending>,
    grants: Vec<Arc<Grant>>,
}

fn direct(socket: &UnixStream, process: Process, b: &Broker) -> Result<peer::Peer> {
    if let Some(peer) = peer::of(socket)
        && peer.chain.first() == Some(&process)
        && b.caller(&peer.chain)? == Caller::Operator
    {
        return Ok(peer);
    }
    refuse(
        "denied",
        "clients require a live direct non-agent connection",
    )
}
impl Link {
    // Pairing changes the sender on this connection only. Other calls keep
    // their original access checks, including the separate terminal check.
    pub(super) fn sender(
        &self,
        socket: &UnixStream,
        process: Process,
        b: &Broker,
    ) -> Result<Caller> {
        let Some(grant) = self.grant.upgrade().filter(|g| g.process == process) else {
            return refuse(
                "denied",
                "open an approved client connection before sending",
            );
        };
        direct(socket, process, b)?;
        Ok(Caller::History {
            name: grant.scope.name.clone(),
            project: grant.scope.project.clone(),
        })
    }
}

impl Clients {
    pub(super) fn prune(&mut self, now: Duration) -> bool {
        self.pending.retain(|p| {
            now < p.expires
                && p.socket.upgrade().is_some_and(|s| !hung_up(&s))
                && peer::alive(p.process.0, p.process.1)
        });
        self.grants
            .retain(|g| peer::alive(g.process.0, g.process.1));
        !self.grants.is_empty()
    }
    fn open(
        &mut self,
        b: &Broker,
        process: Process,
        socket: &Arc<UnixStream>,
        link: &mut Link,
        p: Value,
        now: Duration,
    ) -> Result<Value> {
        let scope = Scope::parse(p)?;
        b.check_client_name(&scope.name)?;
        let weak = Arc::downgrade(socket);
        if let Some(p) = self
            .pending
            .iter()
            .find(|p| p.scope == scope || p.socket.ptr_eq(&weak))
        {
            if p.scope != scope || !p.socket.ptr_eq(&weak) || p.process != process {
                return refuse("denied", "a different pairing is pending");
            }
            return Ok(
                json!({"state":"pending","request":p.request,"expires_in_s":p.expires.saturating_sub(now).as_secs()}),
            );
        }
        if let Some(g) = self.grants.iter().find(|g| g.scope == scope) {
            if g.process != process {
                return refuse(
                    "denied",
                    "another process is using this participant name in this project",
                );
            }
            if link
                .grant
                .upgrade()
                .is_some_and(|prior| !Arc::ptr_eq(&prior, g))
            {
                return refuse(
                    "denied",
                    "use a separate connection per participant and project",
                );
            }
            link.grant = Arc::downgrade(g);
            return Ok(json!({"state":"open","name":scope.name,"project":scope.project}));
        }
        if link.grant.upgrade().is_some() {
            return refuse(
                "denied",
                "use a separate connection per participant and project",
            );
        }
        if self.pending.len() >= MAX_PENDING || self.grants.len() >= MAX_GRANTS {
            return refuse("rate_limited", "too many client pairings");
        }
        let request = new_id("pair_");
        let response = json!({"state":"pending","request":request,"expires_in_s":WINDOW.as_secs()});
        self.pending.push(Pending {
            scope,
            process,
            socket: weak,
            request,
            expires: now + WINDOW,
        });
        Ok(response)
    }
    fn approval(
        &mut self,
        b: &Broker,
        operator: Process,
        reference: Reference,
        allow: bool,
    ) -> Result<Value> {
        let Some(i) = self
            .pending
            .iter()
            .position(|p| p.request == reference.request)
        else {
            return refuse(
                "denied",
                "pairing expired or unknown. Start again in the client",
            );
        };
        let p = &self.pending[i];
        let Some(socket) = p.socket.upgrade() else {
            return refuse("denied", "client disconnected");
        };
        if operator == p.process || hung_up(&socket) {
            return refuse(
                "denied",
                "confirm a live client from a separate operator terminal",
            );
        }
        direct(&socket, p.process, b)?;
        if !allow {
            let program =
                peer::program(p.process.0).map(|s| peer::program_label(&s.to_string_lossy()));
            return Ok(json!({
                "name":p.scope.name, "project":p.scope.project, "pid":p.process.0,
                "program":program, "existing":b.is_history(&p.scope.name)?
            }));
        }
        if self.grants.len() >= MAX_GRANTS {
            return refuse("rate_limited", "too many client grants");
        }
        b.register_client_route(&p.scope.name, &p.scope.project)?;
        let p = self.pending.swap_remove(i);
        self.grants.push(Arc::new(Grant {
            process: p.process,
            scope: p.scope,
        }));
        Ok(Value::Null)
    }
    fn list(&self, b: &Broker, p: Value) -> Result<Value> {
        let (name, project) = if p == json!({}) {
            (String::new(), String::new())
        } else {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Page {
                after: Scope,
            }
            let Page { after } = read(p)?;
            (after.name, after.project)
        };
        let rows = b.routes_after(&name, &project, (PAGE + 1) as i64)?;
        let next = if rows.len() > PAGE {
            let (name, project) = &rows[PAGE - 1];
            json!({"name":name,"project":project})
        } else {
            Value::Null
        };
        let clients: Vec<_> = rows
            .into_iter()
            .take(PAGE)
            .map(|(name, project)| {
                let pid = self
                    .grants
                    .iter()
                    .find(|g| g.scope.name == name && g.scope.project == project)
                    .map(|g| g.process.0);
                json!({"name":name,"project":project,"pid":pid})
            })
            .collect();
        Ok(json!({"clients":clients,"next":next}))
    }

    fn drop_access(&mut self, scope: &Scope) -> bool {
        let before = self.pending.len() + self.grants.len();
        self.pending.retain(|p| &p.scope != scope);
        self.grants.retain(|g| &g.scope != scope);
        self.pending.len() + self.grants.len() < before
    }
}

impl State {
    pub(super) fn client_admin(
        &mut self,
        peer: &peer::Peer,
        socket: &Arc<UnixStream>,
        link: &mut Link,
        method: &str,
        p: Value,
    ) -> Result<Value> {
        let process = peer.chain[0];
        let current = direct(socket, process, &self.b)?;
        let elapsed = em_clock::elapsed();
        if matches!(
            method,
            "client.open" | "client.inspect" | "client.allow" | "client.revoke" | "client.list"
        ) {
            self.clients.prune(elapsed);
        }
        match method {
            "client.list" => self.clients.list(&self.b, p),
            "client.receipt" => {
                let Receipt { scope, id } = read(p)?;
                let scope = Scope::parse(scope)?;
                if let Some(message) = self.b.client_receipt(&scope.name, &scope.project, &id)? {
                    return Ok(json!({"state":"stored","id":id,"message":message}));
                }
                // Each bound Link owns one Weak<Grant> until its connection
                // exits. Only client.open can add one, under this same lock.
                // A send on another link may be waiting to take the lock.
                // Frames on this link are handled in order.
                let unsettled = self.clients.grants.iter().any(|g| {
                    g.scope == scope
                        && Arc::weak_count(g)
                            > usize::from(std::ptr::eq(Arc::as_ptr(g), link.grant.as_ptr()))
                });
                Ok(json!({"state":if unsettled { "unsettled" } else { "absent" },"id":id}))
            }
            "client.open" => self
                .clients
                .open(&self.b, process, socket, link, p, elapsed),
            "client.inspect" | "client.allow" | "client.revoke" => {
                if !peer.tty || !current.tty {
                    return refuse("denied", "approve or revoke in your own terminal");
                }
                if method == "client.revoke" {
                    let scope = Scope::parse(p)?;
                    let removed = self.b.remove_route(&scope.name, &scope.project)?;
                    if !self.clients.drop_access(&scope) && !removed {
                        return refuse(
                            "denied",
                            "no route, pairing or grant matches that name and project",
                        );
                    }
                    return Ok(Value::Null);
                }
                self.clients
                    .approval(&self.b, process, read(p)?, method == "client.allow")
            }
            "client.close" => {
                let Some(grant) = link.grant.upgrade().filter(|g| g.process == process) else {
                    return refuse("denied", "open an approved client connection first");
                };
                if p != json!({}) {
                    return refuse("invalid", "client.close takes an empty object");
                }
                self.clients.drop_access(&grant.scope);
                Ok(Value::Null)
            }
            _ => refuse("unknown_method", "no such client method"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_labels_are_bounded_and_do_not_reorder_text() {
        let path = format!(
            "svc\n\x1b\u{061c}\u{200e}\u{202e}\u{2066}{}",
            "x".repeat(300)
        );
        let shown = peer::program_label(&path);
        assert_eq!(shown.chars().count(), 200);
        assert!(shown.ends_with('…') && !shown.chars().any(unsafe_display));
        assert!(Scope::parse(json!({"name":"test","project":"/a\u{200f}b"})).is_err());
    }

    #[test]
    fn same_pid_and_different_start_does_not_keep_a_grant_alive() {
        let p = peer::process(std::process::id().into()).unwrap();
        let mut clients = Clients::default();
        clients.grants.push(Arc::new(Grant {
            process: (p.pid, p.start.wrapping_add(1)),
            scope: Scope {
                name: "desktop".into(),
                project: "/p".into(),
            },
        }));
        assert!(!clients.prune(Duration::ZERO));
    }
}
