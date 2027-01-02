//! Shared by HTTP and WebSockets. Only the room thread constructs broker callers.
use crate::{
    Failure, Room, agent,
    room::{Access, State},
};
use em_broker::{Caller, Draft, Page};
use em_protocol::{Refusal, VERSION, number, refuse};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{sync::watch, time::Instant};

pub(crate) const MAX_REQUEST: usize = 256 * 1024;
pub(crate) const MAX_REPLY: usize = 512 * 1024;
const PAGE_BYTES: usize = 192 * 1024;

pub(crate) struct Reply {
    pub failure: Option<Failure>,
    pub body: String,
}

impl Failure {
    fn name(self) -> &'static str {
        match self {
            Self::Unauthenticated => "unauthenticated",
            Self::Denied | Self::StaleEpoch => "denied",
            Self::RateLimited => "rate_limited",
            Self::Conflict | Self::NotApplied => "conflict",
            Self::TooLarge => "too_large",
            Self::Unavailable => "unavailable",
        }
    }

    pub(crate) fn reply(self, id: &Value) -> Reply {
        let name = self.name();
        let mut data = json!({"name":name});
        if self == Failure::StaleEpoch {
            data["reason"] = json!("stale_epoch");
        }
        if self == Failure::NotApplied {
            data["reason"] = json!("not_applied");
        }
        Reply {
            failure: Some(self),
            body: json!({"id":id,"error":{"code":number(name),"message":name,"data":data}})
                .to_string(),
        }
    }
}

pub(crate) type Answer = Result<Value, Refusal>;

fn encode(id: &Value, answer: Answer) -> Reply {
    let body = match answer {
        Ok(v) => json!({"id": id, "result":v}),
        Err(e) => {
            json!({"id":id,"error":{"code":number(e.code),"message":e.why,"data":{"name":e.code}}})
        }
    }
    .to_string();
    if body.len() > MAX_REPLY {
        return Failure::TooLarge.reply(id);
    }
    Reply {
        failure: None,
        body,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    v: String,
    id: Value,
    method: String,
    #[serde(deserialize_with = "unique_params")]
    params: Value,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wait {
    epoch: Option<String>,
    after_rev: Option<u64>,
    seconds: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    id: String,
    scope: Option<Scope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    name: String,
    #[serde(alias = "room_id")]
    project: String,
}

pub(crate) fn parse<T: DeserializeOwned>(value: Value) -> Result<T, Refusal> {
    serde_json::from_value(value).map_err(|_| Refusal {
        code: "invalid",
        why: "invalid parameters".into(),
    })
}

fn page(s: &State, mut p: Page) -> Answer {
    let limit = p.limit.unwrap_or(100);
    if !(1..=200).contains(&limit) || (p.after.is_some() && p.before.is_some()) {
        return s.broker.messages(&Caller::Operator, &p);
    }
    let forward = p.after.is_some();
    let mut rows = Vec::new();
    let mut bytes = 0;
    let mut more;
    'pages: loop {
        p.limit = Some((limit - rows.len() as i64).min(4));
        let mut chunk = s.broker.messages(&Caller::Operator, &p)?;
        more = chunk["more"] == true;
        let Some(mut batch) = chunk["messages"].as_array_mut().map(std::mem::take) else {
            return refuse("internal", "invalid page");
        };
        if !forward {
            batch.reverse();
        }
        for item in batch {
            bytes += item.to_string().len() + 1;
            // A valid, large link may exceed the normal page target. Return
            // it alone if it fits a reply so paging can still make progress.
            if bytes > PAGE_BYTES && !rows.is_empty() {
                more = true;
                break 'pages;
            }
            if bytes > MAX_REPLY - 1024 {
                return refuse("invalid", "one message exceeds the remote reply budget");
            }
            let Some(seq) = item["seq"].as_i64() else {
                return refuse("internal", "invalid sequence");
            };
            if forward {
                p.after = Some(seq);
            } else {
                p.before = Some(seq);
            }
            rows.push(item);
        }
        if !more || rows.len() == limit as usize {
            break;
        }
    }
    if !forward {
        rows.reverse();
    }
    Ok(json!({"messages":rows,"more":more}))
}

fn participants(s: &State, sender: Option<&str>) -> Result<Answer, Failure> {
    let raw = s
        .broker
        .participants(&Caller::Operator, false)
        .map_err(|_| Failure::Unavailable)?;
    let mut rows = Vec::new();
    let mut bytes = 0;
    for row in raw.as_array().into_iter().flatten() {
        let mut safe =
            json!({"name":row["name"],"state":row["state"],"project":s.room,"you":false});
        if let Some(r) = &s.registry {
            let name = row["name"].as_str().ok_or(Failure::Unavailable)?;
            if !r.active_recipient(name)? {
                continue;
            }
            safe["remote"] = r.overlay(name, sender)?;
        }
        bytes += safe.to_string().len() + 1;
        if bytes > PAGE_BYTES {
            return Ok(refuse(
                "invalid",
                "participant list exceeds the remote page budget",
            ));
        }
        rows.push(safe);
    }
    Ok(Ok(Value::Array(rows)))
}

fn receipt(s: &State, sender: &str, p: Value) -> Result<Answer, Failure> {
    let query: Receipt = match parse(p) {
        Ok(r) => r,
        Err(e) => return Ok(Err(e)),
    };
    if query
        .scope
        .is_some_and(|scope| scope.name != sender || scope.project != s.room)
    {
        return Err(Failure::Denied);
    }
    let id = query.id;
    let response = match s.broker.client_receipt(sender, &s.room, &id) {
        Ok(Some(message)) => json!({"id":id, "state":"stored", "message":message}),
        // A foreign ID and a missing one must be indistinguishable.
        Ok(None)
        | Err(Refusal {
            code: "not_yours", ..
        }) => {
            let state = if s.unsettled(sender, &id) {
                "unsettled"
            } else {
                "absent"
            };
            json!({"id":id,"state":state})
        }
        Err(e) => return Ok(Err(e)),
    };
    Ok(Ok(response))
}

fn history<'a>(s: &State, p: &'a crate::Principal) -> Result<&'a str, Failure> {
    let name = s.policy.sender(p)?;
    if let Some(reg) = &s.registry {
        reg.owned(name, &p.account, "history")?;
    }
    Ok(name)
}

fn send(s: &State, sender: &str, draft: Draft) -> Answer {
    let caller = Caller::History {
        name: sender.into(),
        project: s.room.clone(),
    };
    let sent = s.broker.send(&caller, draft, s.now())?;
    Ok(self::sent(sent, 0))
}

pub(crate) fn sent(sent: em_broker::Sent, now: i64) -> Value {
    let mut result = json!({"id":sent.id,"repeat":sent.repeat,"note":sent.note});
    if let Some(Value::Object(facts)) = sent.facts
        && let Some(map) = result.as_object_mut()
    {
        map.extend(facts);
    }
    if let Some(fields) = result.as_object_mut()
        && let Some(left) = fields.remove("left")
    {
        fields.insert(
            "left_ms".into(),
            json!(left.as_i64().map(|l| agent::left_ms(l, now))),
        );
    }
    result
}

pub(crate) enum Next {
    Delivery(agent::Waiting, watch::Receiver<()>),
    Done(Answer),
    Pending(Arc<()>, Box<Draft>),
    Wait(Wait, watch::Receiver<i64>),
}

fn observe(s: &State, w: Wait, timeout: bool) -> Result<Next, Failure> {
    let rx = s.changes.subscribe();
    let rev = s.revision()?;
    let changed = w.epoch.as_ref() != Some(&s.epoch) || w.after_rev != Some(rev as u64);
    if changed || timeout || w.seconds == Some(0) {
        Ok(Next::Done(Ok(
            json!({"epoch":s.epoch,"rev":rev,"changed":changed}),
        )))
    } else {
        Ok(Next::Wait(w, rx))
    }
}

fn admit(s: &mut State, a: &Access, method: &str, p: Value) -> Result<Next, Failure> {
    s.check(a)?;
    let principal = &a.principal;
    if matches!(
        method,
        "request.inspect" | "request.retry" | "request.close"
    ) {
        return Ok(Next::Done(crate::leases::operator(s, a, method, p)?));
    }
    if method == "message.send" && agent::selector(&p)
        || s.registry.is_some()
            && (method.starts_with("session.")
                || method.starts_with("delivery.")
                || matches!(
                    method,
                    "host.heartbeat" | "request.checked" | "requests.list"
                ))
    {
        return agent::admit(s, a, method, p);
    }
    let result = match method {
        "message.send" => {
            let sender = history(s, principal)?;
            match parse::<Draft>(p) {
                Ok(draft) => {
                    let guard = s.reserve(sender, draft.id.clone())?;
                    return Ok(Next::Pending(guard, Box::new(draft)));
                }
                Err(e) => Err(e),
            }
        }
        "client.receipt" => receipt(s, history(s, principal)?, p)?,
        "changes.wait" | "participants.list" | "messages.list" if !principal.read => {
            return Err(Failure::Denied);
        }
        "participants.list" => {
            let sender = agent::bound_sender(s, a, p)?;
            participants(s, sender.as_deref())?
        }
        "messages.list" => {
            parse(if p.is_null() { json!({}) } else { p }).and_then(|page_args| page(s, page_args))
        }
        "changes.wait" => match parse::<Wait>(p) {
            Ok(w)
                if w.epoch.is_some() == w.after_rev.is_some()
                    && w.epoch.as_ref().is_none_or(|e| e.len() <= 64) =>
            {
                return observe(s, w, false);
            }
            _ => refuse("invalid", "supply epoch and after_rev together"),
        },
        "requests.list" | "host.heartbeat" | "request.retry" | "request.close"
        | "request.checked" => return Err(Failure::Denied),
        m if m.starts_with("session.") || m.starts_with("delivery.") => {
            return Err(Failure::Denied);
        }
        _ => refuse("unknown_method", "method unavailable on this transport"),
    };
    Ok(Next::Done(result))
}

impl Room {
    async fn commit(
        &self,
        access: Access,
        reservation: Arc<()>,
        mut draft: Draft,
    ) -> Result<Answer, Failure> {
        self.run(move |s| {
            let _hold = reservation;
            s.check(&access)?;
            let from = history(s, &access.principal)?;
            if let Some(reg) = &s.registry {
                for dest in &draft.to {
                    if !reg.active_recipient(dest)? {
                        return Err(Failure::Denied);
                    }
                }
                reg.reserve_message(&mut draft, from)?;
            }
            s.check(&access)?;
            Ok(send(s, from, draft))
        })
        .await
    }

    async fn finish(&self, a: &Access, mut next: Next) -> Result<Answer, Failure> {
        let start = Instant::now();
        loop {
            let access = a.clone();
            match next {
                Next::Done(answer) => return Ok(answer),
                Next::Pending(reservation, draft) => {
                    return self.commit(access, reservation, *draft).await;
                }
                Next::Delivery(w, mut rx) => {
                    rx.changed().await.map_err(|_| Failure::Unavailable)?;
                    drop(rx);
                    next = self.run(move |s| agent::pending(s, &access, w)).await?;
                }
                Next::Wait(wait, mut rx) => {
                    let until = start + Duration::from_secs(wait.seconds.unwrap_or(20).min(30));
                    let expiry = a.principal.expires.saturating_sub(em_clock::wall());
                    let wake = until.min(Instant::now() + expiry.min(Duration::from_secs(30)));
                    let _ = tokio::time::timeout_at(wake, rx.changed()).await;
                    next = self
                        .run(move |s| {
                            s.check(&access)?;
                            observe(s, wait, Instant::now() >= until)
                        })
                        .await?;
                }
            }
        }
    }

    /// Admit each frame synchronously in receive order. Replies and long
    /// polls may finish in any order and always echo their own correlation ID.
    pub(crate) fn dispatch(
        &self,
        a: &Access,
        data: &[u8],
    ) -> impl Future<Output = Reply> + Send + 'static {
        self.dispatch_key(a, data, None)
    }
    pub(crate) fn dispatch_key(
        &self,
        a: &Access,
        data: &[u8],
        header: Option<String>,
    ) -> impl Future<Output = Reply> + Send + 'static {
        let access = a.clone();
        let queued = decode(data).map(
            |Frame {
                 id, method, params, ..
             }| {
                let who = access.clone();
                let admitted = self.run(move |s| {
                    let mut params = params;
                    merge_key(&mut params, header)?;
                    admit(s, &who, &method, params)
                });
                (id, admitted)
            },
        );
        let room = self.clone();
        async move {
            let (id, admitted) = match queued {
                Ok(call) => call,
                Err(reply) => return reply,
            };
            let answer = match admitted.await {
                Ok(next) => room.finish(&access, next).await,
                Err(e) => Err(e),
            };
            match answer {
                Ok(result) => encode(&id, result),
                Err(e) => e.reply(&id),
            }
        }
    }
}

pub(crate) fn merge_key(p: &mut Value, header: Option<String>) -> Result<(), Failure> {
    if let Some(id) = header {
        if !p.is_object() {
            return Err(Failure::Denied);
        }
        if p.get("operation_id")
            .is_some_and(|v| v.as_str() != Some(&id))
        {
            return Err(Failure::Conflict);
        }
        p["operation_id"] = Value::String(id);
    }
    Ok(())
}

// Preserve duplicate detection for identity-bearing keys before a JSON
// object can collapse them. Nested message content stays protocol data.
pub(crate) fn unique_params<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
    struct Params;
    impl<'de> serde::de::Visitor<'de> for Params {
        type Value = Value;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object or null")
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut fields = serde_json::Map::new();
            while let Some((key, value)) = map.next_entry::<String, Value>()? {
                if fields.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate parameter"));
                }
            }
            Ok(Value::Object(fields))
        }
    }
    d.deserialize_any(Params)
}

fn decode(data: &[u8]) -> Result<Frame, Reply> {
    if data.len() > MAX_REQUEST {
        return Err(Failure::TooLarge.reply(&Value::Null));
    }
    let invalid = || encode(&Value::Null, refuse("invalid", "invalid em/0.3 request"));
    let text = std::str::from_utf8(data).map_err(|_| invalid())?;
    // Keep the protocol's exact-number checks on the original bytes.
    em_protocol::read(text).map_err(|_| invalid())?;
    let frame: Frame = serde_json::from_str(text).map_err(|_| invalid())?;
    if !(frame.id.is_string() || frame.id.is_number()) || frame.id.to_string().len() > 256 {
        return Err(invalid());
    }
    if frame.v != VERSION {
        return Err(encode(&frame.id, refuse("invalid", "expected em/0.3")));
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::*;

    #[tokio::test]
    async fn receipt_tracks_admitted_sends_through_cancellation_and_revocation() {
        let r = fixture();
        let a = access(&r, ALICE).await;
        let b = access(&r, BOB).await;
        let aa = a.clone();
        let Next::Pending(permit, _) = r
            .run(move |s| admit(s, &aa, "message.send", ask()))
            .await
            .unwrap()
        else {
            panic!()
        };
        let q = json!({"id":MESSAGE});
        assert_eq!(
            call(&r, &a, "client.receipt", q.clone()).await["result"]["state"],
            "unsettled"
        );
        assert_eq!(
            call(&r, &b, "client.receipt", q.clone()).await["result"]["state"],
            "absent"
        );
        drop(permit);
        assert_eq!(
            call(&r, &a, "client.receipt", q).await["result"]["state"],
            "absent"
        );
        let aa = a.clone();
        let Next::Pending(permit, draft) = r
            .run(move |s| admit(s, &aa, "message.send", ask()))
            .await
            .unwrap()
        else {
            panic!()
        };
        r.revoke_credential(key(ALICE)).await.unwrap();
        assert!(matches!(
            r.commit(a.clone(), permit, *draft).await,
            Err(Failure::Unauthenticated)
        ));
        let other = access(&r, SEND).await;
        assert_eq!(
            call(&r, &other, "client.receipt", json!({"id":MESSAGE})).await["result"]["state"],
            "absent"
        );
        assert_eq!(
            call(&r, &a, "message.send", ask()).await["error"]["data"]["name"],
            "unauthenticated"
        );
    }
}
