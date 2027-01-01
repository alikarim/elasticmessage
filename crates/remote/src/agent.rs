//! Methods reached only on a room with a cross-store adapter.
use crate::{
    Failure, Role,
    leases::{Fence, Participant, Registry},
    room::{Access, State},
    rpc::{Answer, MAX_REPLY, Next, parse, sent},
};
use em_broker::{Caller, Draft, Point};
use em_protocol::{Kind, refuse};
use serde::Deserialize;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Failure>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    name: String,
    tasks_from: Option<Vec<String>>,
    operation_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateArgs {
    state: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    r#ref: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Take {
    point: Point,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    receipt: Vec<(i64, i64)>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Checked {
    id: String,
    attempt: u64,
    key: String,
    found: String,
    note: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    after: i64,
    limit: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wait {
    seconds: Option<u64>,
    only_idle: Option<bool>,
}

pub(crate) struct Waiting {
    fence: Fence,
    idle: bool,
    until: i64,
}

fn supervisor(s: &State, a: &Access, admin: bool) -> Result<()> {
    let p = &a.principal;
    let scopes = s.policy.tokens.host_scopes(&a.key);
    let role = s.policy.members.role(&p.account);
    let authorized = if admin {
        role == Some(Role::Owner) && scopes.admin
    } else {
        matches!(role, Some(Role::Member | Role::Owner))
            && scopes.supervise
            && p.host
                .as_ref()
                .is_some_and(|h| !h.is_empty() && h.len() <= 128)
    };
    if p.history.is_some() || !authorized {
        return Err(Failure::Denied);
    }
    Ok(())
}

fn registry(s: &State) -> Result<&Registry> {
    s.registry.as_ref().ok_or(Failure::Denied)
}

fn fence(p: &mut Value) -> Result<Fence> {
    let obj = p.as_object_mut().ok_or(Failure::Denied)?;
    let mut f = json!({});
    for key in ["session_id", "lease_id", "lease_epoch"] {
        f[key] = obj.remove(key).ok_or(Failure::Denied)?;
    }
    parse(f).map_err(|_| Failure::Denied)
}

pub(crate) fn selector(p: &Value) -> bool {
    ["session_id", "lease_id", "lease_epoch"]
        .iter()
        .any(|k| p.get(k).is_some())
}

fn agent(s: &State, a: &Access, f: &Fence, grace: bool, admin: bool) -> Result<Caller> {
    supervisor(s, a, admin)?;
    registry(s)?.authorize(&s.broker, &a.principal, f, grace, admin)
}

pub(crate) fn bound_sender(s: &State, a: &Access, mut p: Value) -> Result<Option<String>> {
    if !selector(&p) {
        return Ok(None);
    }
    let f = fence(&mut p)?;
    let Caller::Agent { name, .. } = agent(s, a, &f, false, false)? else {
        return Err(Failure::Denied);
    };
    Ok(a.principal.send.then_some(name))
}

pub(crate) fn pending(s: &State, a: &Access, w: Waiting) -> Result<Next> {
    s.check(a)?;
    agent(s, a, &w.fence, false, false)?;
    let rx = s.delivery.subscribe();
    let result = s.broker.pending(&w.fence.session_id, w.idle, s.now());
    if let Ok(None) = result
        && registry(s)?.now_ms < w.until
    {
        return Ok(Next::Delivery(w, rx));
    }
    Ok(Next::Done(result.map(
        |p| json!({"pending":p.map(|v|if v==Point::Idle{"idle"}else{"working"})}),
    )))
}

pub(crate) fn left_ms(seconds: i64, now: i64) -> i64 {
    seconds
        .saturating_mul(1000)
        .saturating_sub(now % 1000)
        .max(0)
}

fn take(s: &State, f: &Fence, point: Point, now: i64) -> Answer {
    let Some(t) = s.broker.take(&f.session_id, point, now / 1000)? else {
        return Ok(Value::Null);
    };
    let mut items = Vec::new();
    for item in t.items {
        let mut v = item.what;
        v["text"] = Value::String(item.text);
        v["receipt"] = json!(item.receipt);
        v["left_ms"] = json!(item.left.map(|v| left_ms(v, now)));
        items.push(v);
    }
    let data = json!({"items":items});
    if data.to_string().len() > MAX_REPLY - 1024 {
        s.broker.release(&f.session_id, &t.receipt, now / 1000)?;
        return refuse("invalid", "delivery exceeds the remote reply budget");
    }
    Ok(data)
}

fn send(s: &State, a: &Access, caller: &Caller, name: &str, d: Draft, now: i64) -> Result<Answer> {
    let reg = registry(s)?;
    if !a.principal.send {
        return Err(Failure::Denied);
    }
    for dest in &d.to {
        if !reg.active_recipient(dest)? || d.kind == Kind::Task && !reg.can_task(dest, name)? {
            return Err(Failure::Denied);
        }
    }
    Ok(s.broker
        .send(caller, d, now / 1000)
        .map(|out| sent(out, now)))
}

// Agent mutations complete in the serialized admission job. There is no
// authorization token carried across an await or into another transaction.
pub(crate) fn admit(s: &mut State, a: &Access, method: &str, mut p: Value) -> Result<Next> {
    macro_rules! args {
        ($t:ty) => {
            match parse::<$t>(p) {
                Ok(v) => v,
                Err(e) => return Ok(Next::Done(Err(e))),
            }
        };
    }
    let principal = &a.principal;
    if method == "session.open" {
        supervisor(s, a, false)?;
        let open = args!(Open);
        if open
            .operation_id
            .is_some_and(|id| !em_protocol::id_ok(&id, "op_"))
        {
            return Err(Failure::Denied);
        }
        let r = s.registry.as_mut().ok_or(Failure::Denied)?;
        return Ok(Next::Done(Ok(r.open(
            &s.broker,
            principal,
            open.name,
            open.tasks_from,
        )?)));
    }
    let f = fence(&mut p)?;
    let admin = method == "session.evict";
    let grace = admin || matches!(method, "session.end" | "host.heartbeat");
    let c = agent(s, a, &f, grace, admin)?;
    let Caller::Agent { name, session } = &c else {
        return Err(Failure::Denied);
    };
    let now = registry(s)?.now_ms;
    let result = match method {
        "host.heartbeat" | "session.end" | "session.evict" => {
            if p != json!({}) {
                return Err(Failure::Denied);
            }
            let reg = s.registry.as_mut().ok_or(Failure::Denied)?;
            if method == "host.heartbeat" {
                Ok(reg.heartbeat(&f)?)
            } else {
                Ok(reg.end(&s.broker, &f, admin)?)
            }
        }
        "session.state" => s
            .broker
            .set_state(session, &args!(StateArgs).state)
            .map(|_| Value::Null),
        "session.ref" => {
            let r = args!(Reference).r#ref;
            if r.is_empty() || r.len() > 256 || r.chars().any(char::is_control) {
                return Err(Failure::Denied);
            }
            s.broker
                .set_ref(session, &r, now / 1000)
                .map(|_| Value::Null)
        }
        "delivery.wait" => {
            let w = args!(Wait);
            return pending(
                s,
                a,
                Waiting {
                    fence: f,
                    idle: w.only_idle.unwrap_or(false),
                    until: now + (w.seconds.unwrap_or(30).min(30) as i64) * 1000,
                },
            );
        }
        "delivery.take" => take(s, &f, args!(Take).point, now),
        "delivery.confirm" | "delivery.release" => {
            let r = args!(Receipt).receipt;
            if method == "delivery.confirm" {
                s.broker.confirm(session, &r, now / 1000)
            } else {
                s.broker.release(session, &r, now / 1000)
            }
            .map(|_| Value::Null)
        }
        "message.send" => send(s, a, &c, name, args!(Draft), now)?,
        "request.checked" => {
            let q = args!(Checked);
            if !principal.send || !registry(s)?.debtor(&q.id, name)? {
                return Err(Failure::Denied);
            }
            s.broker
                .checked(
                    &c,
                    &q.id,
                    Some(q.attempt),
                    &q.key,
                    &q.found,
                    &q.note,
                    now / 1000,
                )
                .map(|_| Value::Null)
        }
        "requests.list" => {
            let q: Page = parse(p).map_err(|_| Failure::Denied)?;
            Ok(registry(s)?.outstanding(name, q.after, q.limit)?)
        }
        _ => return Err(Failure::Denied),
    };
    Ok(Next::Done(result))
}

pub(crate) enum Control {
    Participants,
    Reconcile,
    Evict(String),
}

pub(crate) fn control(s: &mut State, a: &Access, action: Control, p: Value) -> Result<Value> {
    s.check(a)?;
    let admin = matches!(action, Control::Evict(_))
        || matches!(action, Control::Participants) && p["action"] == "retire";
    supervisor(s, a, admin)?;
    let reg = s.registry.as_mut().ok_or(Failure::Denied)?;
    match action {
        Control::Participants => {
            let change: Participant = parse(p).map_err(|_| Failure::Denied)?;
            if let Participant::Register { name, mode } = &change
                && mode == "history"
                && !s.policy.members.owns_history(&a.principal.account, name)
            {
                return Err(Failure::Denied);
            }
            reg.participant(&s.broker, &a.principal, admin, change)
        }
        Control::Reconcile => reg.note(&a.principal, parse(p).map_err(|_| Failure::Denied)?),
        Control::Evict(session) => {
            // Resolve the exact path ID. A later session of the same name
            // cannot become the target of an old eviction request.
            let f: Fence = if p == json!({}) {
                reg.for_eviction(&session)?
            } else {
                parse(p).map_err(|_| Failure::Denied)?
            };
            if f.session_id != session {
                return Err(Failure::Denied);
            }
            reg.authorize(&s.broker, &a.principal, &f, true, true)?;
            reg.end(&s.broker, &f, true)
        }
    }
}
