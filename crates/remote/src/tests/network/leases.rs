//! Disposable on-disk fixtures. Exercise the real loopback bindings, including
//! the scope checks at the worker and the broker's own decisions.
use super::*;
use crate::leases::{Disposable, Setup};
use rusqlite::{Connection, OpenFlags};
use std::path::PathBuf;

// Give every scenario its own frozen process clock when opted in, including
// the transport cases that also run in the ordinary workspace suite.
macro_rules! isolate {
    ($name:ident) => {
        #[cfg(feature = "test-clock")]
        if !clock::in_child(module_path!(), stringify!($name)) {
            return;
        }
    };
}

mod journal;

const REG: &str = "/v0.3/rooms/room_a/participants";
const NOTES: &str = "/v0.3/rooms/room_a/reconciliation";
const OWNER: &str = "test-admin";
const OTHER: &str = "test-second-host";
const HISTORY: &str = "test-history";

struct Hosts(Tokens);
impl Authenticator for Hosts {
    fn resolve(&self, key: &Credential) -> Option<&Principal> {
        self.0.get(key)
    }
    fn revoke(&mut self, key: &Credential) {
        self.0.remove(key);
    }
    fn host_scopes(&self, k: &Credential) -> HostScopes {
        HostScopes {
            supervise: *k != key(READ),
            admin: *k == key(OWNER),
        }
    }
}

struct Pair(PathBuf);
impl Drop for Pair {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Pair {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(em_protocol::new_id("em-leases-"));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }
    fn inspect(&self, file: &str) -> Connection {
        Connection::open_with_flags(self.0.join(file), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }
    fn count(&self, file: &str, sql: &str) -> i64 {
        self.inspect(file).query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn room(&self) -> Result<Room, Failure> {
        let mut tokens = Tokens::new();
        let mut members = Membership::default();
        for (token, account, host, role) in [
            (ALICE, "alice", "first", Role::Member),
            (OTHER, "alice", "second", Role::Member),
            (BOB, "bob", "third", Role::Member),
            (OWNER, "admin", "fourth", Role::Owner),
            (READ, "alice", "first", Role::Member),
            (HISTORY, "alice", "first", Role::Member),
            ("observer", "guest", "guest", Role::Observer),
            ("no-send", "alice", "first", Role::Member),
        ] {
            tokens.insert(
                key(token),
                Principal {
                    account: account.into(),
                    host: Some(host.into()),
                    history: (token == HISTORY).then(|| "reader".into()),
                    read: true,
                    send: token != "no-send",
                    expires: Duration::MAX,
                },
            );
            members.roles.insert(account.into(), role);
        }
        members
            .history_owners
            .insert("reader".into(), "alice".into());
        let b = Broker::open(&self.0.join("em.db")).unwrap();
        Room::start_inner(
            ID,
            b,
            Default::default(),
            Hosts(tokens),
            members,
            Some(Setup {
                path: &self.0,
                adapter: Disposable,
            }),
        )
    }
    async fn server(&self) -> Server {
        Server::start(self.room().unwrap()).await
    }
    async fn workers(&self) -> (Server, Value, Value) {
        let s = self.server().await;
        s.register(ALICE, "lead").await;
        s.register(BOB, "worker").await;
        s.grant(&["lead"]).await;
        let a = s.open(ALICE, "lead").await;
        let b = s.open(BOB, "worker").await;
        (s, a, b)
    }
}

fn bound(f: &Value, mut args: Value) -> Value {
    for k in ["session_id", "lease_id", "lease_epoch"] {
        args[k] = f[k].clone();
    }
    args
}
fn post(kind: &str, to: &str, text: &str) -> Value {
    json!({"kind":kind,"to":[to],"parts":[{"type":"text","text":text}]})
}
fn answer(kind: &str, id: &Value) -> Value {
    json!({"kind":kind,"reply_to":id,"parts":[{"type":"text","text":"report"}]})
}
fn check(id: &Value) -> Value {
    json!({"id":id,"attempt":1,"key":"check1","found":"unclear","note":"no independent evidence"})
}
fn note_for(b: &Value, id: &Value) -> Value {
    json!({"session_id":b["session_id"],"obligation_id":id,"operation_id":"op_0123456789","attempt":1,"note":"late observation"})
}

impl Server {
    async fn register(&self, token: &str, name: &str) -> Value {
        let (status, result) = self
            .http(
                REG,
                token,
                &json!({"action":"register","name":name,"mode":"agent"}).to_string(),
            )
            .await;
        assert_eq!(status, 200, "{result}");
        result
    }
    async fn grant(&self, senders: &[&str]) {
        let grants = json!({"action":"grants","name":"worker","allow_tasks_from":senders});
        assert_eq!(self.http(REG, BOB, &grants.to_string()).await.0, 200);
    }
    async fn open(&self, token: &str, name: &str) -> Value {
        self.ok(token, "session.open", json!({"name":name})).await
    }
    async fn ok(&self, token: &str, method: &str, p: Value) -> Value {
        let (code, v) = self.http(RPC, token, &frame(1, method, p)).await;
        assert_eq!(code, 200, "{method}: {v}");
        assert!(v.get("result").is_some(), "{method}: {v}");
        v["result"].clone()
    }
    async fn deny(&self, token: &str, method: &str, p: Value) -> Value {
        let (code, v) = self.http(RPC, token, &frame(2, method, p)).await;
        assert_eq!(code, 403, "{method}: {v}");
        assert_eq!(v["error"]["data"]["name"], "denied");
        v["error"]["data"].clone()
    }
    async fn send(&self, a: &Value, draft: Value) -> Value {
        self.ok(ALICE, "message.send", bound(a, draft)).await["id"].clone()
    }
    async fn take(&self, b: &Value) -> Value {
        self.ok(BOB, "delivery.take", bound(b, json!({"point":"idle"})))
            .await
    }
    async fn confirm(&self, b: &Value, item: &Value) {
        self.ok(
            BOB,
            "delivery.confirm",
            bound(b, json!({"receipt":[item["receipt"]]})),
        )
        .await;
    }
    async fn accepted(&self, a: &Value, b: &Value) -> Value {
        let id = self.send(a, post("task", "worker", "work")).await;
        let t = self.take(b).await;
        assert_eq!(t["items"][0]["id"], id);
        self.confirm(b, &t["items"][0]).await;
        let sent = self
            .ok(BOB, "message.send", bound(b, answer("accept", &id)))
            .await;
        assert_eq!(sent["state"], "accepted");
        id
    }
    async fn stop(self) {
        let mut rx = self.room.run(|s| Ok(s.changes.subscribe())).await.unwrap();
        drop(self);
        timeout(DEADLINE, async { while rx.changed().await.is_ok() {} })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn preview_cannot_enable_agent_methods() {
    isolate!(preview_cannot_enable_agent_methods);
    let s = Server::start(fixture()).await;
    let caps = s.http("/v0.3/capabilities", "", "").await.1;
    assert!(caps.get("presence_ttl_s").is_none());
    assert_eq!(s.http(REG, ALICE, "{}").await.0, 404);
    assert_eq!(s.http(NOTES, ALICE, "{}").await.0, 404);
    s.deny(ALICE, "session.open", json!({"name":"lead"})).await;
}

#[tokio::test]
async fn r11_r12_one_open_across_hosts_and_permanent_name_reservation() {
    isolate!(r11_r12_one_open_across_hosts_and_permanent_name_reservation);
    let d = Pair::new();
    let s = d.server().await;
    let registered = s.register(ALICE, "lead").await;
    let p = frame(
        1,
        "session.open",
        json!({"name":"lead","operation_id":"op_0000000001"}),
    );
    let q = frame(
        2,
        "session.open",
        json!({"name":"lead","operation_id":"op_0000000002"}),
    );
    let (one, two) = tokio::join!(s.http(RPC, ALICE, &p), s.http(RPC, OTHER, &q));
    let (f, token) = match (one.0, two.0) {
        (200, 403) => (one.1["result"].clone(), ALICE),
        (403, 200) => (two.1["result"].clone(), OTHER),
        _ => panic!("{one:?} {two:?}"),
    };
    assert_eq!(
        d.count("em.db", "SELECT COUNT(*) FROM sessions WHERE state<>'gone'"),
        1
    );
    let retire = json!({"action":"retire","name":"lead"}).to_string();
    assert_eq!(s.http(REG, OWNER, &retire).await.0, 403);
    s.ok(token, "session.end", bound(&f, json!({}))).await;
    s.deny(BOB, "session.open", json!({"name":"lead"})).await;
    assert_eq!(s.http(REG, ALICE, &retire).await.0, 403);
    assert_eq!(s.http(REG, OWNER, &retire).await.0, 200);
    s.stop().await;
    let s = d.server().await;
    for mode in ["history", "agent"] {
        let reg = json!({"action":"register","name":"lead","mode":mode}).to_string();
        assert_eq!(s.http(REG, BOB, &reg).await.0, 403);
    }
    assert_eq!(s.http(REG, OWNER, &retire).await.0, 403);
    s.deny(ALICE, "session.open", json!({"name":"lead"})).await;
    let db = d.inspect("meta.db");
    let (id, generation): (String, i64) = db
        .query_row(
            "SELECT participant_id,generation FROM participants WHERE status='retired'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(registered["participant_id"], id);
    assert_eq!(generation, 2);
}

#[tokio::test]
async fn cross_account_grants_require_reopen_and_removal_is_immediate() {
    isolate!(cross_account_grants_require_reopen_and_removal_is_immediate);
    let d = Pair::new();
    let s = d.server().await;
    s.register(ALICE, "lead").await;
    s.register(BOB, "worker").await;
    let a = s.open(ALICE, "lead").await;
    let b = s.open(BOB, "worker").await;
    let send = bound(&a, post("task", "worker", "work"));
    s.deny(ALICE, "message.send", send.clone()).await;
    s.grant(&["lead"]).await;
    s.deny(ALICE, "message.send", send.clone()).await;
    s.ok(BOB, "session.end", bound(&b, json!({}))).await;
    let restricted = s
        .ok(
            BOB,
            "session.open",
            json!({"name":"worker","tasks_from":[]}),
        )
        .await;
    s.deny(ALICE, "message.send", send.clone()).await;
    s.ok(BOB, "session.end", bound(&restricted, json!({})))
        .await;
    let b = s.open(BOB, "worker").await;
    let peers = s.ok(ALICE, "participants.list", bound(&a, json!({}))).await;
    assert_eq!(
        peers[1]["remote"],
        json!({"owner":"bob","host":"third","presence":"online","can_task":true})
    );
    for row in peers.as_array().unwrap() {
        assert_eq!(row.as_object().unwrap().len(), 5);
        for key in ["pid", "lease_id", "lease_epoch", "session_id", "reach"] {
            assert!(!row.to_string().contains(key))
        }
    }
    let task = s.ok(ALICE, "message.send", send.clone()).await;
    let id = task["id"].clone();
    assert!(id.is_string());
    s.grant(&[]).await;
    s.deny(ALICE, "message.send", send.clone()).await;
    s.grant(&["lead"]).await;
    s.deny(ALICE, "message.send", send).await;
    let retire = json!({"action":"retire","name":"worker"});
    s.ok(BOB, "session.end", bound(&b, json!({}))).await;
    assert_eq!(s.http(REG, OWNER, &retire.to_string()).await.0, 403);
    assert_eq!(s.open(BOB, "worker").await["owed"], 1);
    assert_eq!(d.count("em.db", "SELECT COUNT(*) FROM obligations"), 1);
}

#[tokio::test]
async fn r18_only_the_bound_supervisor_can_act_on_either_transport() {
    isolate!(r18_only_the_bound_supervisor_can_act_on_either_transport);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    let id = s.accepted(&a, &b).await;
    let mut ws = s.ws(ALICE).await.unwrap();
    for (method, p) in [
        ("delivery.wait", json!({"seconds":0})),
        ("delivery.take", json!({"point":"idle"})),
        ("delivery.confirm", json!({"receipt":[[1,1]]})),
        ("delivery.release", json!({"receipt":[[1,1]]})),
        ("session.state", json!({"state":"idle"})),
        ("session.ref", json!({"ref":"changed"})),
        ("host.heartbeat", json!({})),
        ("session.end", json!({})),
        ("session.evict", json!({})),
        ("request.checked", check(&id)),
        ("message.send", answer("done", &id)),
        ("requests.list", json!({"after":0,"limit":5})),
    ] {
        let call = frame(1, method, bound(&b, p));
        let (status, body) = s.http(RPC, ALICE, &call).await;
        assert_eq!(status, 403, "{method}");
        write(&mut ws, call).await;
        assert_eq!(read(&mut ws).await, body);
    }
    for token in [HISTORY, READ, OTHER, "observer"] {
        s.deny(token, "session.end", bound(&a, json!({}))).await;
    }
    s.deny(
        "no-send",
        "message.send",
        bound(&a, post("ask", "worker", "x")),
    )
    .await;
    s.deny(ALICE, "request.checked", bound(&a, check(&id)))
        .await;
    for k in ["lease_epoch", "lease_id", "session_id"] {
        let mut bad = bound(&a, json!({}));
        bad[k] = if k == "lease_epoch" {
            json!(99)
        } else {
            b[k].clone()
        };
        s.deny(ALICE, "host.heartbeat", bad).await;
    }
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM obligations WHERE state='accepted'"
        ),
        1
    );
}

#[tokio::test]
async fn r03_r19_eviction_retains_bounded_evidence_without_authority() {
    isolate!(r03_r19_eviction_retains_bounded_evidence_without_authority);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    let id = s.accepted(&a, &b).await;
    let mut n = note_for(&b, &id);
    assert_eq!(s.http(NOTES, BOB, &n.to_string()).await.0, 403);
    let path = format!(
        "/v0.3/rooms/room_a/sessions/{}/evict",
        b["session_id"].as_str().unwrap()
    );
    let triple = bound(&b, json!({})).to_string();
    assert_eq!(s.http(&path, ALICE, &triple).await.0, 403);
    assert_eq!(s.http(&path, OWNER, &triple).await.0, 200);
    let new = s.open(BOB, "worker").await;
    assert_eq!(s.http(&path, OWNER, &triple).await.0, 403);
    assert_eq!(
        s.deny(BOB, "host.heartbeat", bound(&b, json!({}))).await["reason"],
        "stale_epoch"
    );
    s.deny(BOB, "request.checked", bound(&b, check(&id))).await;
    s.deny(BOB, "message.send", bound(&b, answer("done", &id)))
        .await;
    let cursor = s.ok(BOB, "changes.wait", json!({})).await;
    for (field, bad) in [
        ("operation_id", json!("op_short")),
        ("obligation_id", json!("msg_0000000000")),
        ("session_id", json!("ses_")),
        ("note", json!("x".repeat(4001))),
        ("note", json!("a\0b")),
        ("note", json!("  ")),
        ("attempt", json!(2)),
    ] {
        let mut wrong = n.clone();
        wrong[field] = bad;
        assert_eq!(s.http(NOTES, BOB, &wrong.to_string()).await.0, 403);
    }
    assert_eq!(s.http(NOTES, ALICE, &n.to_string()).await.0, 403);
    n["note"] = json!("🌿".repeat(4000));
    for _ in 0..crate::leases::PER_OBLIGATION {
        assert_eq!(s.http(NOTES, BOB, &n.to_string()).await.0, 200);
    }
    assert_eq!(s.http(NOTES, BOB, &n.to_string()).await.0, 429);
    assert_eq!(s.ok(BOB, "changes.wait", json!({})).await, cursor);
    assert_eq!(d.count("em.db", "SELECT COUNT(*) FROM findings"), 0);
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM obligations WHERE state='uncertain' AND attempt=1"
        ),
        1
    );
    s.stop().await;
    let s = d.server().await;
    assert_eq!(
        d.count("meta.db", "SELECT COUNT(*) FROM reconciliation"),
        crate::leases::PER_OBLIGATION
    );
    s.ok(BOB, "host.heartbeat", bound(&new, json!({}))).await;
}

#[cfg(feature = "test-clock")]
mod clock;

#[tokio::test]
async fn r19_room_quota_is_shared_across_obligations_and_reopens() {
    isolate!(r19_room_quota_is_shared_across_obligations_and_reopens);
    use crate::leases::{PER_OBLIGATION, PER_ROOM};
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    let mut notes = Vec::new();
    for i in 0..=PER_ROOM / PER_OBLIGATION {
        let id = s
            .send(&a, post("task", "worker", &format!("work {i}")))
            .await;
        let item = &s.take(&b).await["items"][0];
        assert_eq!(item["id"], id);
        s.confirm(&b, item).await;
        notes.push(note_for(&b, &id).to_string());
    }
    s.ok(BOB, "session.end", bound(&b, json!({}))).await;
    let access = s.room.login(ID, key(BOB)).await.unwrap();
    for i in 0..PER_ROOM {
        let a = access.clone();
        let note = serde_json::from_str(&notes[(i / PER_OBLIGATION) as usize]).unwrap();
        let result = s
            .room
            .run(move |state| {
                crate::agent::control(state, &a, crate::agent::Control::Reconcile(None), note)
            })
            .await
            .unwrap();
        assert!(result["note_id"].is_string());
    }
    s.stop().await;
    let s = d.server().await;
    assert_eq!(s.http(NOTES, BOB, notes.last().unwrap()).await.0, 429);
    assert_eq!(
        d.count("meta.db", "SELECT COUNT(*) FROM reconciliation"),
        PER_ROOM
    );
}

#[tokio::test]
async fn inconsistent_live_bindings_block_readiness() {
    isolate!(inconsistent_live_bindings_block_readiness);
    for change in [
        "generation=generation+1",
        "host_id='wrong'",
        "lease_epoch=2",
    ] {
        let d = Pair::new();
        let (s, _, _) = d.workers().await;
        s.stop().await;
        let db = Connection::open(d.0.join("meta.db")).unwrap();
        assert_eq!(
            db.execute(
                &format!("UPDATE leases SET {change} WHERE host_id='third'"),
                []
            )
            .unwrap(),
            1
        );
        drop(db);
        assert!(matches!(d.room(), Err(Failure::Unavailable)));
    }
}

#[tokio::test]
async fn history_routes_require_both_owners_and_respect_retirement() {
    isolate!(history_routes_require_both_owners_and_respect_retirement);
    let d = Pair::new();
    let s = d.server().await;
    let register = json!({"action":"register","name":"reader","mode":"history"}).to_string();
    assert_eq!(s.http(REG, BOB, &register).await.0, 403);
    assert_eq!(s.http(REG, ALICE, &register).await.0, 200);
    s.deny(ALICE, "session.open", json!({"name":"reader"}))
        .await;
    s.register(ALICE, "worker").await;
    let f = s.open(ALICE, "worker").await;
    let msg = post("inform", "worker", "question coming");
    let id = s.ok(HISTORY, "message.send", msg.clone()).await["id"].clone();
    s.deny(HISTORY, "message.send", bound(&f, msg.clone()))
        .await;
    s.ok(ALICE, "session.end", bound(&f, json!({}))).await;
    s.stop().await;
    let s = d.server().await;
    assert_eq!(
        s.ok(HISTORY, "client.receipt", json!({"id":id})).await["state"],
        "stored"
    );
    let f = s.open(ALICE, "worker").await;
    let delivery = s
        .ok(ALICE, "delivery.take", bound(&f, json!({"point":"idle"})))
        .await;
    s.ok(
        ALICE,
        "delivery.confirm",
        bound(&f, json!({"receipt":[delivery["items"][0]["receipt"]]})),
    )
    .await;
    s.ok(ALICE, "session.end", bound(&f, json!({}))).await;
    for name in ["worker", "reader"] {
        assert_eq!(
            s.http(
                REG,
                OWNER,
                &json!({"action":"retire","name":name}).to_string()
            )
            .await
            .0,
            200
        );
        s.deny(HISTORY, "message.send", msg.clone()).await;
    }
    s.deny(HISTORY, "client.receipt", json!({"id":id})).await;
    assert_eq!(d.count("em.db", "SELECT COUNT(*) FROM client_projects"), 0);
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM messages WHERE sender='reader'"
        ),
        1
    );
}

#[tokio::test]
async fn r18_same_owner_delegation_and_scoped_request_pages() {
    isolate!(r18_same_owner_delegation_and_scoped_request_pages);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    s.register(BOB, "helper").await;
    let h = s.open(BOB, "helper").await;
    let first = s.accepted(&a, &b).await;
    let mut delegate = post("task", "lead", "please review");
    delegate["reply_to"] = first.clone();
    s.deny(BOB, "message.send", bound(&b, delegate.clone()))
        .await;
    delegate["to"] = json!(["helper"]);
    delegate["from"] = json!("lead");
    delegate["host_id"] = json!("first");
    delegate["pid"] = json!(42);
    let second = s.ok(BOB, "message.send", bound(&b, delegate)).await["id"].clone();
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM messages WHERE sender='worker' AND kind='task'"
        ),
        1
    );
    let page = json!({"after":0,"limit":1});
    for (token, f, expected) in [(ALICE, &a, &first), (BOB, &b, &first), (BOB, &h, &second)] {
        let v = s.ok(token, "requests.list", bound(f, page.clone())).await;
        let requests = v["requests"].as_array().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["id"], *expected);
        assert_eq!(requests[0].as_object().unwrap().len(), 3);
        if f != &h {
            let next = json!({"after":v["next"],"limit":1});
            let q = s.ok(token, "requests.list", bound(f, next)).await;
            if f == &b {
                assert_eq!(q["requests"][0]["id"], second);
            } else {
                assert_eq!(q["requests"], json!([]));
            }
        }
    }
    for p in [
        json!({}),
        json!({"after":0,"limit":51}),
        json!({"after":0,"limit":1,"all":true}),
    ] {
        s.deny(BOB, "requests.list", bound(&b, p)).await;
    }
    s.deny(HISTORY, "requests.list", page).await;
}

#[tokio::test]
async fn r03_r18_unconfirmed_delivery_cannot_authorize_findings() {
    isolate!(r03_r18_unconfirmed_delivery_cannot_authorize_findings);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    let id = s.send(&a, post("task", "worker", "private task")).await;
    let t = s.take(&b).await;
    let receipt = json!({"receipt":[t["items"][0]["receipt"]]});
    let path = format!(
        "/v0.3/rooms/room_a/sessions/{}/evict",
        b["session_id"].as_str().unwrap()
    );
    assert_eq!(s.http(&path, OWNER, "{}").await.0, 200);
    let new = s.open(BOB, "worker").await;
    assert_eq!(s.http(&path, OWNER, "{}").await.0, 403);
    for (method, p) in [
        ("session.ref", json!({"ref":"old"})),
        ("session.state", json!({"state":"idle"})),
        ("session.end", json!({})),
        ("delivery.take", json!({"point":"idle"})),
        ("delivery.wait", json!({"seconds":0})),
        ("delivery.confirm", receipt.clone()),
        ("delivery.release", receipt),
        ("request.checked", check(&id)),
        ("message.send", answer("done", &id)),
        ("host.heartbeat", json!({})),
    ] {
        assert_eq!(
            s.deny(BOB, method, bound(&b, p)).await["reason"],
            "stale_epoch"
        );
    }
    let (status, body) = s
        .http(
            RPC,
            BOB,
            &frame(2, "request.checked", bound(&new, check(&id))),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(body["error"]["data"]["name"], "denied");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("never confirmed")
    );
    assert_eq!(d.count("em.db", "SELECT COUNT(*) FROM findings"), 0);
    assert_eq!(
        d.count("em.db", "SELECT COUNT(*) FROM sessions WHERE state<>'gone'"),
        2
    );
}

#[tokio::test]
async fn r18_foreign_and_unrecognized_sessions_return_the_same_denial() {
    isolate!(r18_foreign_and_unrecognized_sessions_return_the_same_denial);
    let d = Pair::new();
    let (s, _, b) = d.workers().await;
    let foreign = bound(&b, json!({}));
    let mut unknown = foreign.clone();
    unknown["session_id"] = json!("ses_0000000000");
    assert_eq!(
        s.deny(ALICE, "host.heartbeat", foreign).await,
        s.deny(ALICE, "host.heartbeat", unknown).await,
    );
}

#[tokio::test]
async fn oversized_broker_delivery_returns_the_unshown_claim() {
    isolate!(oversized_broker_delivery_returns_the_unshown_claim);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    // A broker-side message can be larger than the network request cap.
    // Exercise the reply limit independently of the incoming frame limit.
    s.room
        .run(move |state| {
            let sender = Caller::Agent {
                session: a["session_id"].as_str().unwrap().to_string(),
                name: "lead".into(),
            };
            let url = format!("https://example.test/{}", "q".repeat(crate::rpc::MAX_REPLY));
            let draft = serde_json::from_value(json!({
                "kind":"inform","to":["worker"],"parts":[{"type":"url","url":url}]
            }))
            .unwrap();
            state.broker.send(&sender, draft, state.now()).unwrap();
            Ok(())
        })
        .await
        .unwrap();
    let (status, body) = s
        .http(
            RPC,
            BOB,
            &frame(1, "delivery.take", bound(&b, json!({"point":"idle"}))),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(body["error"]["data"]["name"], "invalid");
    assert!(!body.to_string().contains("example.test"));
    assert_eq!(
        d.count("em.db", "SELECT COUNT(*) FROM claims WHERE released=1"),
        1
    );
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM deliveries WHERE visible=0 AND state='queued'"
        ),
        1
    );
}
