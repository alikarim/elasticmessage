//! Fenced foreground sessions. The host owns the process and the SDK owns
//! every request ID, remote capability and durable effect marker.
use super::*;
use em_protocol::{id_ok, name_ok, new_id};
use std::{
    cell::Cell,
    os::unix::net::{UnixListener, UnixStream},
};
use store::Store;
mod bridge;
mod store;
#[cfg(test)]
mod tests;

/// Trusted foreground launcher. A host must hold exec until release and
/// authenticate callback ancestry on the connected socket, including start
/// identity. Quiescence includes any remaining members of the old group.
pub trait LaunchHost {
    fn identity(&self) -> (i64, i64);
    fn alive(&self) -> bool;
    fn peer(&self, stream: &UnixStream) -> bool;
    fn release(&self, check_first: bool) -> Result<()>;
    fn quiescent(&self, pid: i64, start: i64) -> bool;
    fn adapter(&self) -> &str;
}

pub struct Supervisor<'a> {
    remote: &'a Remote,
    store: Store,
    name: String,
}
struct Launch {
    id: String,
    phase: String,
    pid: i64,
    start: i64,
    stop: String,
    epoch: i64,
    fence: Option<Value>,
}
pub(super) fn pending(profiles: &Profiles, p: &Profile, c: &Credential) -> Result<Value> {
    Store::open(profiles, p, c)?.pending()
}
impl Remote {
    pub fn supervisor<'a>(&'a self, profiles: &Profiles) -> Result<Supervisor<'a>> {
        let Mode::Agent { name, .. } = &self.profile.mode else {
            return Err(Error::Denied);
        };
        Ok(Supervisor {
            remote: self,
            name: name.clone(),
            store: Store::open(profiles, &self.profile, &self.credential)?,
        })
    }
}
fn valid_fence(f: &Value) -> bool {
    f.as_object().is_some_and(|m| m.len() == 3)
        && f["session_id"].as_str().is_some_and(|s| id_ok(s, "ses_"))
        && ["lease_id", "lease_epoch"]
            .iter()
            .all(|k| f[*k].as_u64().is_some_and(|n| (1..=MAX_ID).contains(&n)))
}
fn tuple(f: &Value) -> Result<Fence<'_>> {
    if !valid_fence(f) {
        return Err(Error::Protocol);
    }
    Ok(Fence {
        session_id: f["session_id"].as_str().ok_or(Error::Protocol)?,
        lease_id: f["lease_id"].as_u64().ok_or(Error::Protocol)?,
        lease_epoch: f["lease_epoch"].as_u64().ok_or(Error::Protocol)?,
    })
}
fn payload(name: &str, mut tasks: Vec<String>) -> Result<Value> {
    tasks.sort();
    if !name_ok(name)
        || tasks.len() > 256
        || tasks.windows(2).any(|w| w[0] == w[1])
        || tasks.iter().any(|n| !name_ok(n))
    {
        return Err(Error::Profile);
    }
    Ok(json!({"name":name,"tasks_from":tasks,"operation_id":new_id("op_")}))
}
fn transient(e: Error) -> bool {
    matches!(
        e,
        Error::Network | Error::Unavailable | Error::Busy | Error::Changed
    )
}
fn elapsed(boot: &str, then: Duration) -> Result<Duration> {
    match em_clock::since(boot, then, &em_clock::boot(), em_clock::elapsed()) {
        em_clock::Since::Same(d) => Ok(d),
        _ => Err(Error::Changed),
    }
}
impl Supervisor<'_> {
    pub fn pending(&self) -> Result<Value> {
        self.store.pending()
    }
    pub async fn reconcile(&self, action: &str, text: &str) -> Result<Value> {
        let (key, body, prior) = self.store.note(action, text)?;
        if let Some(id) = prior {
            return Ok(json!({"note_id":id}));
        }
        let v = self
            .remote
            .exchange(None, Some((&key, body.to_string())))
            .await?;
        let id = v["note_id"]
            .as_str()
            .filter(|id| id_ok(id, "note_"))
            .ok_or(Error::Protocol)?;
        let recorded = self.store.execute(
            "UPDATE notes SET phase='Recorded',receipt=?,payload=NULL
             WHERE id=? AND phase='MayHaveSent'",
            [id, key.as_str()],
        )?;
        if recorded != 1 {
            return Err(Error::Storage);
        }
        cut("note.recorded");
        Ok(json!({"note_id":id}))
    }

    // A policy close, generic 403 or null-ID error cannot prove that a lease
    // expired. Only probe a dead launch's heartbeat after its stop was fenced.
    async fn confirm_loss(&self, l: &Launch) -> Result<()> {
        let f = l.fence.as_ref().ok_or(Error::Storage)?;
        Cursor::parse(&self.remote.rpc("changes.wait", json!({})).await?)?;
        match self.remote.rpc("host.heartbeat", f.clone()).await {
            Err(Error::Stale) => self.store.transition(&l.id, &l.phase, "Stale"),
            Err(e) => Err(e),
            Ok(_) => Err(Error::Changed),
        }
    }
    async fn stop(&self, l: &Launch) -> Result<()> {
        let mut p = l.fence.clone().ok_or(Error::Storage)?;
        p["operation_id"] = json!(l.stop);
        self.store.transition(&l.id, &l.phase, "Stopping")?;

        match self.remote.rpc("session.end", p).await {
            Ok(Value::Null) => self.store.transition(&l.id, "Stopping", "Ended"),
            Err(Error::Stale) => {
                self.confirm_loss(&self.store.launch()?.ok_or(Error::Storage)?)
                    .await
            }
            Err(e) => Err(e),
            _ => Err(Error::Protocol),
        }
    }
    pub async fn recover_stop(&self, quiet: impl Fn(i64, i64) -> bool) -> Result<()> {
        if let Some(l) = self.store.launch()? {
            if !quiet(l.pid, l.start) {
                return Err(Error::Quiescence);
            }
            match l.phase.as_str() {
                "Prepared" | "Ended" | "Stale" => (),
                "MayHaveSent" => return Err(Error::LostLaunch),
                "Live" | "Stopping" => self.stop(&l).await?,
                _ => return Err(Error::Storage),
            }
        }
        Ok(())
    }

    async fn open(&self, h: &impl LaunchHost, tasks: Vec<String>, replace: bool) -> Result<Value> {
        let p = payload(&self.name, tasks)?;
        self.recover_stop(|pid, start| h.quiescent(pid, start))
            .await?;
        let last = self.store.launch()?;
        let stale = last
            .as_ref()
            .is_some_and(|l| l.phase == "Stale" || (l.phase == "Prepared" && l.fence.is_some()));
        if stale != replace {
            return Err(if stale { Error::Replace } else { Error::Denied });
        }
        let epoch = last.map_or(0, |l| l.epoch);
        let id = p["operation_id"].as_str().ok_or(Error::Protocol)?;
        self.store.prepare_open(h.identity(), &p, epoch)?;
        if !h.alive() {
            return Err(Error::Quiescence);
        }
        self.store.transition(id, "Prepared", "MayHaveSent")?;

        for n in 0..3 {
            if !h.alive() {
                return Err(Error::LostLaunch);
            }
            match self.remote.rpc("session.open", p.clone()).await {
                Ok(r) => {
                    return self.store.opened(id, &r);
                }
                Err(e) if transient(e) && n < 2 => {
                    tokio::time::sleep(Duration::from_millis(250 << n)).await
                }
                Err(e) => {
                    if n == 0
                        && matches!(
                            e,
                            Error::Denied
                                | Error::Rejected
                                | Error::NotApplied
                                | Error::Busy
                                | Error::Conflict
                        )
                    {
                        self.store.transition(
                            id,
                            "MayHaveSent",
                            if stale { "Stale" } else { "Ended" },
                        )?;
                    }
                    return Err(e);
                }
            }
        }
        Err(Error::LostLaunch)
    }

    async fn heartbeat(&self, h: &impl LaunchHost, f: &Value) -> Result<()> {
        if !h.alive() {
            return Err(Error::Quiescence);
        }
        let r = self.remote.rpc("host.heartbeat", f.clone()).await?;
        if !r["expires_at_broker_ms"].is_u64() {
            return Err(Error::Protocol);
        }
        Ok(())
    }

    async fn online(
        &self,
        h: &impl LaunchHost,
        f: &Value,
        listener: &tokio::net::UnixListener,
        replace: bool,
        released: &Cell<bool>,
    ) -> Result<()> {
        let boot = em_clock::boot();
        let renewed = Cell::new(em_clock::elapsed());
        self.heartbeat(h, f).await?;
        let control = async {
            loop {
                tokio::time::sleep(
                    Duration::from_secs(5).saturating_sub(elapsed(&boot, renewed.get())?),
                )
                .await;
                let now = em_clock::elapsed();
                if elapsed(&boot, renewed.get())? > Duration::from_secs(6) {
                    return Err(Error::Changed);
                }
                self.heartbeat(h, f).await?;
                if elapsed(&boot, now)? > Duration::from_secs(5) {
                    return Err(Error::Changed);
                }
                renewed.set(now);
            }
        };
        let data = async {
            let ws = self.remote.socket().await?;
            let snapshot = ws.snapshot(Some(&tuple(f)?)).await?;
            self.store.execute(
                "UPDATE launch SET cursor=? WHERE phase='Live'",
                [json!(snapshot.cursor).to_string()],
            )?;
            let live = || {
                h.alive()
                    && elapsed(&boot, renewed.get()).is_ok_and(|age| age < Duration::from_secs(6))
            };
            if !live() {
                return Err(Error::Changed);
            }
            if !released.get() {
                let check = replace
                    || snapshot
                        .requests
                        .as_ref()
                        .is_some_and(|rs| rs.iter().any(|v| v["state"] == "uncertain"));
                h.release(check)?;
                released.set(true);
            }
            tokio::select! {biased;
              e=ws.disconnected()=>Err(e),
              r=self.serve(h,listener,&ws,f,&live)=>r
            }
        };
        tokio::select! {biased;r=control=>r,r=data=>r}
    }

    /// Run a single gated launch to exit or loss of authority. The caller
    /// must reap the child on every return, including errors.
    pub async fn run(
        &self,
        h: &impl LaunchHost,
        listener: UnixListener,
        tasks: Vec<String>,
        replace: bool,
    ) -> Result<()> {
        listener.set_nonblocking(true)?;
        let listener = tokio::net::UnixListener::from_std(listener)?;
        let f = self.open(h, tasks, replace).await?;
        let released = Cell::new(false);
        // Dropping the data future closes all local callbacks and prevents any
        // further renewal before the reserved HTTPS stop is sent.
        let run = async {
            let mut backoff = 0;
            loop {
                let before = em_clock::elapsed();
                match self.online(h, &f, &listener, replace, &released).await {
                    Err(e) if transient(e) => {
                        if em_clock::elapsed().saturating_sub(before) > Duration::from_secs(10) {
                            backoff = 0
                        }
                        tokio::time::sleep(Duration::from_millis(250 << backoff)).await;
                        backoff = (backoff + 1).min(4);
                    }
                    r => return r,
                }
            }
        };
        let exit = async {
            while h.alive() {
                tokio::time::sleep(Duration::from_millis(40)).await
            }
        };
        let result = tokio::select! {biased;_=exit=>Ok(()),r=run=>r};
        drop(listener);
        let l = self.store.launch()?.ok_or(Error::Storage)?;
        if result == Err(Error::Stale) {
            self.confirm_loss(&l).await?;
            return Err(Error::Replace);
        }
        self.stop(&l).await?;
        result
    }
}
