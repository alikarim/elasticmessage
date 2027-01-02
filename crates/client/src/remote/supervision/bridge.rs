//! A local callback carries adapter arguments only. Identity comes from the
//! launching process and task facts come from the current room.
use super::*;
use futures_util::{StreamExt, stream::FuturesUnordered};
use std::{cell::RefCell, collections::HashMap};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream as Stream,
    time::timeout,
};

struct Grant {
    obligation: String,
    attempt: i64,
    boot: String,
    at: Duration,
    left: Option<Duration>,
}
impl Grant {
    fn current(&self) -> bool {
        elapsed(&self.boot, self.at).is_ok_and(|d| self.left.is_none_or(|left| d < left))
    }
}
#[derive(Default)]
struct Facts {
    // Only the latest claim for an item may authorize a local confirmation.
    claims: HashMap<i64, (i64, Value)>,
    tasks: HashMap<String, i64>,
    grants: HashMap<String, Grant>,
    last: HashMap<String, Value>,
}
fn pair(v: &Value) -> Result<(i64, i64)> {
    if v.as_array().is_none_or(|l| l.len() != 2) {
        return Err(Error::Denied);
    }
    Ok((
        v[0].as_i64().ok_or(Error::Denied)?,
        v[1].as_i64().ok_or(Error::Denied)?,
    ))
}
impl Facts {
    fn observe(&mut self, v: &Value) -> Result<()> {
        if v.is_null() {
            return Ok(());
        }
        for i in v["items"].as_array().ok_or(Error::Protocol)? {
            if !i["text"].is_string() || i.get("receipt").is_none() {
                return Err(Error::Protocol);
            }
            if !i["receipt"].is_null() {
                let (seq, n) = pair(&i["receipt"])?;
                if self.claims.len() >= 4096 {
                    return Err(Error::Busy);
                }
                let fact = json!({
                    "type": i["type"], "kind": i["kind"], "attempt": i["attempt"],
                    "id": i["id"], "about": i["about"]
                });
                self.claims.insert(seq, (n, fact));
            }
        }
        Ok(())
    }
    fn receipts(&mut self, p: &Value, finish: Option<bool>) -> Result<()> {
        for item in p["receipt"].as_array().ok_or(Error::Denied)? {
            let (seq, n) = pair(item)?;
            let (current, fact) = self.claims.get(&seq).ok_or(Error::Denied)?;
            if n != *current {
                return Err(Error::Denied);
            }
            if let Some(confirm) = finish {
                if confirm && (fact["kind"] == "task" || fact["type"] == "check") {
                    let field = if fact["type"] == "check" {
                        "about"
                    } else {
                        "id"
                    };
                    let id = fact[field]
                        .as_str()
                        .filter(|s| id_ok(s, "msg_"))
                        .ok_or(Error::Protocol)?;
                    if self.tasks.len() >= 4096 {
                        return Err(Error::Busy);
                    }
                    self.tasks
                        .insert(id.into(), fact["attempt"].as_i64().ok_or(Error::Protocol)?);
                }
                self.claims.remove(&seq);
            }
        }
        Ok(())
    }
}

fn callback(line: &str) -> Result<(String, Value)> {
    let mut v = wire::parse(line)?;
    if v["id"] != 1
        || v["v"] != em_protocol::VERSION
        || v.as_object().is_none_or(|o| o.len() != 4)
        || v.get("params").is_none()
    {
        return Err(Error::Denied);
    }
    let mut p = v["params"].take();
    let m = v["method"].as_str().ok_or(Error::Denied)?;
    if m == "participants.list" && p.is_null() {
        p = json!({})
    }
    let keys: &[&str] = match m {
        "participants.list" | "requests.list" => &[],
        "session.state" => &["state"],
        "session.ref" => &["ref"],
        "delivery.wait" => &["only_idle", "seconds"],
        "delivery.take" => &["point"],
        "delivery.confirm" | "delivery.release" => &["receipt"],
        "message.send" => &[
            "to",
            "kind",
            "reply_to",
            "parts",
            "attempt",
            "deliver_within_s",
            "expires_in_s",
            "start_within_s",
        ],
        "request.checked" => &["id", "attempt", "found", "note"],
        "action.begin" => &["action"],
        _ => return Err(Error::Denied),
    };
    if p.as_object()
        .is_none_or(|o| o.keys().any(|k| !keys.contains(&k.as_str())))
    {
        return Err(Error::Denied);
    }
    if m == "delivery.wait" {
        let n = p["seconds"].as_u64().ok_or(Error::Denied)?;
        p["seconds"] = json!(n.min(30));
    }
    Ok((m.into(), p))
}

struct Bridge<'a> {
    owner: &'a Supervisor<'a>,
    ws: &'a Socket,
    f: &'a Value,
    facts: RefCell<Facts>,
    serial: tokio::sync::Mutex<()>,
}
impl Supervisor<'_> {
    pub(super) async fn serve(
        &self,
        h: &impl LaunchHost,
        listener: &tokio::net::UnixListener,
        ws: &Socket,
        f: &Value,
        live: &impl Fn() -> bool,
    ) -> Result<()> {
        let bridge = Bridge {
            owner: self,
            ws,
            f,
            facts: RefCell::new(Facts::default()),
            serial: tokio::sync::Mutex::new(()),
        };
        let mut peers = FuturesUnordered::new();
        loop {
            tokio::select! {
             result=peers.next(),if !peers.is_empty()=>{if let Some(Err(e))=result{return Err(e)}},
             socket=listener.accept(),if peers.len()<8=>{
                let stream=socket?.0.into_std()?;
                if h.peer(&stream){peers.push(bridge.respond(h,stream,live))}
             }
            }
        }
    }
}
impl Bridge<'_> {
    async fn respond(
        &self,
        h: &impl LaunchHost,
        stream: UnixStream,
        live: &impl Fn() -> bool,
    ) -> Result<()> {
        let mut io = Stream::from_std(stream)?;
        let mut line = String::new();
        let mut reader = BufReader::new((&mut io).take(REQUEST as u64 + 1));
        if !matches!(
            timeout(Duration::from_secs(1), reader.read_line(&mut line)).await,
            Ok(Ok(_))
        ) || !line.ends_with('\n')
        {
            return Ok(());
        }
        let Ok((m, p)) = callback(&line) else {
            return Ok(());
        };
        let _guard = if m == "delivery.wait" {
            None
        } else {
            Some(self.serial.lock().await)
        };
        let stream = io.into_std()?;
        if !live() || !h.peer(&stream) {
            return Ok(());
        }
        let mut io = Stream::from_std(stream)?;
        let result = self.dispatch(h, &m, p, live).await;
        if !live() {
            return Err(Error::Changed);
        }
        let reply = match result {
            Ok(r) => json!({"id":1,"result":r}),
            Err(e)
                if matches!(
                    e,
                    Error::Network
                        | Error::Storage
                        | Error::Changed
                        | Error::Policy
                        | Error::Binding
                        | Error::Stale
                        | Error::Credential
                ) =>
            {
                return Err(e);
            }
            Err(e) => json!({"id":1,"error":{"message":e.label()}}),
        };
        let out = format!("{reply}\n");
        if out.len() <= REPLY {
            let _ = timeout(Duration::from_secs(1), io.write_all(out.as_bytes())).await;
        }
        Ok(())
    }
    async fn current(&self, id: &str, attempt: i64, state: &str) -> Result<()> {
        let rows = sync::outstanding(self.ws, &tuple(self.f)?).await?;
        if !rows
            .iter()
            .any(|v| v["id"] == id && v["attempt"] == attempt && v["state"] == state)
        {
            return Err(Error::Denied);
        }
        Ok(())
    }
    async fn dispatch(
        &self,
        h: &impl LaunchHost,
        m: &str,
        p: Value,
        live: &impl Fn() -> bool,
    ) -> Result<Value> {
        let sid = tuple(self.f)?.session_id;
        let store = &self.owner.store;
        let mut args = p.clone();
        for (k, v) in self.f.as_object().ok_or(Error::Storage)? {
            args[k] = v.clone()
        }
        let (field, prefix) = match m {
            "participants.list" => {
                let mut list = self.ws.call(m, json!({})).await?;
                for row in list.as_array_mut().ok_or(Error::Protocol)? {
                    if !row["name"].is_string() {
                        return Err(Error::Protocol);
                    }
                    let me = row["name"] == self.owner.name;
                    row["you"] = json!(me);
                    if me {
                        row["host"] = json!(h.adapter())
                    }
                }
                return Ok(list);
            }
            "requests.list" => {
                let mut list = sync::outstanding(self.ws, &tuple(self.f)?).await?;
                let facts = self.facts.borrow();
                for row in &mut list {
                    if let Some(a) = row["id"].as_str().and_then(|s| facts.tasks.get(s))
                        && row["attempt"] == *a
                    {
                        row["kind"] = json!("task")
                    }
                }
                return Ok(json!(list));
            }
            "delivery.wait" => return self.ws.call(m, args).await,
            "delivery.take" => {
                let r = self.ws.call(m, args).await?;
                self.facts.borrow_mut().observe(&r)?;
                return Ok(r);
            }
            "delivery.confirm" | "delivery.release" => {
                self.facts.borrow_mut().receipts(&p, None)?;
                if !self.ws.call(m, args).await?.is_null() {
                    return Err(Error::Protocol);
                }
                self.facts
                    .borrow_mut()
                    .receipts(&p, Some(m == "delivery.confirm"))?;
                return Ok(Value::Null);
            }
            "action.begin" => {
                let id = p["action"].as_str().ok_or(Error::Denied)?;
                let grant = self
                    .facts
                    .borrow_mut()
                    .grants
                    .remove(id)
                    .ok_or(Error::Denied)?;
                if !grant.current() {
                    return Err(Error::Denied);
                }
                self.current(&grant.obligation, grant.attempt, "accepted")
                    .await?;
                if !live() || !grant.current() {
                    return Err(Error::Denied);
                }
                store.begin(sid, id)?;
                if !live() || !grant.current() {
                    return Err(Error::Denied);
                }
                return Ok(json!(true));
            }
            "session.ref" | "session.state" => {
                if self.facts.borrow().last.get(m) == Some(&p) {
                    return Ok(Value::Null);
                }
                ("operation_id", "op_")
            }
            "message.send" => ("id", "msg_"),
            "request.checked" => ("key", "fnd_"),
            _ => return Err(Error::Denied),
        };
        let accept = m == "message.send" && p["kind"] == "accept";
        let task = if accept || m == "request.checked" {
            let id = p[if accept { "reply_to" } else { "id" }]
                .as_str()
                .ok_or(Error::Denied)?;
            let attempt = p["attempt"].as_i64().unwrap_or(1);
            if self.facts.borrow().tasks.get(id) != Some(&attempt) || h.adapter() == "mcp" {
                return Err(Error::Denied);
            }
            self.current(id, attempt, if accept { "open" } else { "uncertain" })
                .await?;
            args["attempt"] = json!(attempt);
            Some((id.to_owned(), attempt))
        } else {
            None
        };
        if !live() {
            return Err(Error::Changed);
        }
        let (id, uncertain) = store.prepare_call(sid, m, &mut args, field, prefix)?;
        if !live() {
            return Err(Error::Changed);
        }
        let boot = em_clock::boot();
        let at = em_clock::elapsed();
        let mut result = match self.ws.call(m, args).await {
            Ok(v) => v,
            Err(e) => {
                if !uncertain
                    && matches!(
                        e,
                        Error::Rejected
                            | Error::Denied
                            | Error::TooLarge
                            | Error::Busy
                            | Error::NotApplied
                    )
                {
                    store.record(&id, "refused")?
                }
                return Err(e);
            }
        };
        if m == "message.send" {
            if (result["id"] != id && result["repeat"] != true)
                || !result["id"].as_str().is_some_and(|s| id_ok(s, "msg_"))
                || !result["repeat"].is_boolean()
                || !result["note"].is_string()
                || result.get("remote_begin").is_some()
            {
                return Err(Error::Protocol);
            }
            store.record(&id, result["id"].as_str().ok_or(Error::Protocol)?)?;
        } else {
            if !result.is_null() {
                return Err(Error::Protocol);
            }
            store.record(&id, "ok")?;
        }
        if accept {
            let (obligation, attempt) = task.ok_or(Error::Denied)?;
            if uncertain
                || result["id"] != id
                || result["repeat"] != false
                || result["state"] != "accepted"
                || result["attempt"] != attempt
                || result.get("why") != Some(&Value::Null)
            {
                return Err(Error::Denied);
            }
            let left = match result.get("left_ms") {
                Some(Value::Null) => None,
                Some(n) => Some(Duration::from_millis(n.as_u64().ok_or(Error::Protocol)?)),
                None => return Err(Error::Protocol),
            };
            let grant = Grant {
                obligation,
                attempt,
                boot,
                at,
                left,
            };
            if !live() || !grant.current() {
                return Err(Error::Denied);
            }
            let action = store.reserve(sid, &grant.obligation, attempt)?;
            self.facts.borrow_mut().grants.insert(action.clone(), grant);
            result = json!({"id":id,"remote_begin":action});
        } else if m.starts_with("session.") {
            self.facts.borrow_mut().last.insert(m.to_owned(), p);
        } else if m == "message.send"
            && matches!(p["kind"].as_str(), Some("done" | "failed" | "decline"))
        {
            store.execute(
                "UPDATE actions SET phase='Finished'
                 WHERE session=? AND obligation=? AND attempt=?",
                rusqlite::params![
                    sid,
                    p["reply_to"].as_str(),
                    p["attempt"].as_i64().unwrap_or(1)
                ],
            )?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c15_no_control_channel() {
        for (m, p) in [
            ("session.open", json!({})),
            ("session.end", json!({})),
            ("session.evict", json!({})),
            ("host.heartbeat", json!({})),
            ("request.close", json!({})),
            ("request.retry", json!({})),
            ("client.receipt", json!({})),
            ("message.send", json!({"from":"other"})),
            ("message.send", json!({"id":"msg_1234567890"})),
            ("delivery.take", json!({"lease_epoch":4})),
            ("request.checked", json!({"key":"foreign"})),
        ] {
            assert!(
                callback(&json!({"v":"em/0.3","id":1,"method":m,"params":p}).to_string()).is_err()
            )
        }
    }
    #[test]
    fn c20_latest_receipt_does_not_age_out_locally() {
        let mut facts = Facts::default();
        let receipt = |n| json!({"receipt":[[10,n]]});
        for n in [1, 2] {
            let item = json!({
                "type":"request", "kind":"task", "id":"msg_1234567890",
                "text":"text", "attempt":1, "receipt":[10,n]
            });
            facts.observe(&json!({"items":[item]})).unwrap();
        }
        assert_eq!(facts.receipts(&receipt(1), Some(true)), Err(Error::Denied));
        assert!(facts.tasks.is_empty());
        facts.receipts(&receipt(2), Some(true)).unwrap();
        assert_eq!(facts.tasks["msg_1234567890"], 1);
    }
    #[test]
    fn c20_strict_budget_including_sleep() {
        let boot = em_clock::boot();
        let mut grant = Grant {
            boot,
            at: em_clock::elapsed(),
            left: Some(Duration::ZERO),
            attempt: 1,
            obligation: "task".into(),
        };
        assert!(!grant.current());
        grant.left = None;
        assert!(grant.current());
        grant.boot.push('x');
        assert!(!grant.current());
    }
}
