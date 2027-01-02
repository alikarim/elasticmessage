//! Exercise the public constructor with real TLS, separate disposable pairs
//! and abrupt process exits. No production credential or persistent room.
use super::*;

const DECIDE: &str = "operator";
const WRONG: &str = "other-operator";
const ADMIN: &str = "room-operator";

struct Principals(Tokens);
impl Authenticator for Principals {
    fn resolve(&self, k: &Credential) -> Option<&Principal> {
        self.0.get(k)
    }
    fn revoke(&mut self, k: &Credential) {
        self.0.remove(k);
    }
    fn operator_subject(&self, k: &Credential) -> Option<&str> {
        [DECIDE, WRONG, ADMIN].into_iter().find(|v| key(v) == *k)
    }
    fn host_scopes(&self, k: &Credential) -> HostScopes {
        HostScopes {
            supervise: self.resolve(k).is_some_and(|p| p.host.is_some()),
            admin: key(OWNER) == *k,
        }
    }
}
struct Members(Membership, bool);
impl Authorizer for Members {
    fn role(&self, account: &str) -> Option<Role> {
        self.0.role(account)
    }
    fn owns_history(&self, a: &str, n: &str) -> bool {
        self.0.owns_history(a, n)
    }
    fn revoke(&mut self, a: &str) {
        self.0.revoke(a)
    }
    fn room_owner_may_decide(&self) -> bool {
        self.1
    }
}
struct Evidence;
impl EvidencePolicy for Evidence {
    fn verify(&self, c: &RetryContext<'_>, r: &str) -> Option<RetryProof> {
        assert_eq!(
            (c.room, c.debtor, c.operator, c.attempt),
            (ID, "worker", DECIDE, 1)
        );
        match r {
            "protected" => Some(RetryProof::Dedup {
                effect_key: c.obligation.into(),
            }),
            "ordered" | "reversed" => Some(RetryProof::QuiescentThenAbsent {
                barrier: c.snapshot.into(),
                quiescent_at: 2,
                absent_at: if r == "ordered" { 3 } else { 1 },
            }),
            _ => None,
        }
    }
}

fn identities(delegate: bool) -> (Principals, Members) {
    let mut t = Tokens::new();
    let mut m = Membership::default();
    for (token, account, host) in [
        (ALICE, "alice", Some("a")),
        (OTHER, "alice", Some("b")),
        (BOB, "bob", Some("c")),
        (OWNER, "owner", Some("admin")),
        (DECIDE, "bob", None),
        (WRONG, "alice", None),
        (ADMIN, "owner", None),
    ] {
        t.insert(
            key(token),
            Principal {
                account: account.into(),
                host: host.map(String::from),
                history: None,
                read: true,
                send: host.is_some(),
                expires: Duration::MAX,
            },
        );
        m.roles.insert(
            account.into(),
            if account == "owner" {
                Role::Owner
            } else {
                Role::Member
            },
        );
    }
    m.history_owners.insert("reader".into(), "alice".into());
    (Principals(t), Members(m, delegate))
}

fn open(path: &Path, mode: OpenMode) -> Result<Room, Failure> {
    let (t, m) = identities(false);
    Room::with_evidence(ID, path, mode, t, m, Evidence)
}
impl Pair {
    fn path(&self) -> PathBuf {
        self.0.join("room")
    }
    fn meta(&self) -> Connection {
        self.inspect("room/meta.db")
    }
    async fn durable(&self) -> Server {
        Server::start(open(&self.path(), OpenMode::CreateNew).unwrap()).await
    }
    async fn resume(&self) -> Server {
        Server::start(open(&self.path(), OpenMode::Resume).unwrap()).await
    }
}
fn op(n: u32) -> String {
    format!("op_{n:010}")
}
fn worker() -> Value {
    json!({"name":"worker","operation_id":op(4)})
}
fn participant(n: u32, name: &str, mode: &str) -> Value {
    json!({"action":"register","name":name,"mode":mode,"operation_id":op(n)})
}
impl Server {
    async fn meta_call(&self, token: &str, p: Value) -> Value {
        let (status, result) = self.http(REG, token, &p.to_string()).await;
        assert_eq!(status, 200, "{p} -> {result}");
        result
    }
    async fn provision(&self) -> (Value, Value) {
        self.meta_call(ALICE, participant(1, "lead", "agent")).await;
        self.meta_call(BOB, participant(2, "worker", "agent")).await;
        self.meta_call(BOB,json!({"action":"grants","name":"worker","operation_id":op(3),"allow_tasks_from":["lead"]})).await;
        let a = self
            .ok(
                ALICE,
                "session.open",
                json!({"operation_id":op(5),"name":"lead"}),
            )
            .await;
        let b = self.ok(BOB, "session.open", worker()).await;
        (a, b)
    }
    async fn expect(&self, status: u16, user: &str, method: &str, args: Value) {
        let (actual, v) = self.http(RPC, user, &frame(2, method, args)).await;
        assert_eq!(actual, status, "{method} -> {v}");
    }
    async fn interrupted(&self) -> (Value, Value, Value) {
        let (a, b) = self.provision().await;
        let id = self.accepted(&a, &b).await;
        self.ok(BOB, "session.end", bound(&b, json!({"operation_id":op(6)})))
            .await;
        let new = self
            .ok(
                BOB,
                "session.open",
                json!({"name":"worker","operation_id":op(7)}),
            )
            .await;
        (id, b, new)
    }
    async fn inspect_request(&self, id: &Value) -> Value {
        self.ok(DECIDE, "request.inspect", json!({"id":id})).await
    }
}
fn choice(view: &Value, n: u32) -> Value {
    json!({"operation_id":op(n),"id":view["id"],"attempt":view["attempt"],"findings":view["findings_total"],"snapshot":view["snapshot"]})
}

#[tokio::test]
async fn r01_receipts_across_connections_replacement_and_restart() {
    isolate!(r01_receipts_across_connections_replacement_and_restart);
    let d = Pair::new();
    let s = d.durable().await;
    let registration = participant(2, "worker", "agent");
    let before = s.meta_call(BOB, registration.clone()).await;
    assert_eq!(s.meta_call(BOB, registration).await, before);
    s.expect(403, BOB, "session.open", json!({"name":"worker"}))
        .await;
    let first = s.ok(BOB, "session.open", worker()).await;
    let mut ws = s.ws(BOB).await.unwrap();
    write(&mut ws, frame(73, "session.open", worker())).await;
    let replay = read(&mut ws).await;
    assert_eq!(replay["id"], 73);
    assert_eq!(replay["result"], first);
    drop(ws);
    s.expect(
        409,
        BOB,
        "session.open",
        json!({"operation_id":op(4),"name":"worker","tasks_from":[]}),
    )
    .await;
    s.expect(403, ALICE, "session.open", worker()).await;
    let stop = bound(&first, json!({"operation_id":op(8)}));
    s.ok(BOB, "session.end", stop.clone()).await;
    s.stop().await;
    let s = d.resume().await;
    let next = s
        .ok(
            BOB,
            "session.open",
            json!({"name":"worker","operation_id":op(9)}),
        )
        .await;
    assert_eq!(next["lease_epoch"], 2);
    assert_eq!(s.ok(BOB, "session.open", worker()).await, first);
    assert!(s.ok(BOB, "session.end", stop).await.is_null());
    s.ok(BOB, "host.heartbeat", bound(&next, json!({}))).await;
    assert_eq!(d.count("room/em.db", "SELECT COUNT(*) FROM sessions"), 2);
    assert_eq!(
        d.count(
            "room/meta.db",
            "SELECT COUNT(*) FROM operations WHERE state='Confirmed'"
        ),
        4
    );
}

#[tokio::test]
async fn r02_decision_snapshot_evidence_and_audit() {
    isolate!(r02_decision_snapshot_evidence_and_audit);
    let d = Pair::new();
    let s = d.durable().await;
    let (id, old, new) = s.interrupted().await;
    let initial = s.inspect_request(&id).await;
    let mut req = choice(&initial, 20);
    req["proof"] = json!("protected");
    for who in [WRONG, ADMIN, BOB, ALICE, OWNER] {
        for (m, p) in [
            ("request.inspect", json!({"id":id})),
            ("request.retry", req.clone()),
            ("request.close", choice(&initial, 20)),
        ] {
            s.expect(403, who, m, p).await;
        }
    }
    for proof in ["reversed", "assertion", ""] {
        let mut bad = req.clone();
        bad["proof"] = json!(proof);
        s.expect(403, DECIDE, "request.retry", bad).await;
    }
    let note = note_for(&old, &id).to_string();
    assert_eq!(s.http(NOTES, BOB, &note).await.0, 403);
    let header = "Idempotency-Key: op_1234500001\r\n";
    let record = s.http_header(NOTES, BOB, &note, header).await;
    assert_eq!(record.0, 200);
    assert_eq!(s.http_header(NOTES, BOB, &note, header).await, record);
    assert_eq!(
        d.count("room/meta.db", "SELECT count(*) FROM reconciliation"),
        1
    );
    s.expect(409, DECIDE, "request.retry", req).await;
    let stale = s.inspect_request(&id).await;
    let mut first = check(&id);
    first["note"] = json!("🪶".repeat(8000));
    for n in 1..=7 {
        let mut p = first.clone();
        p["key"] = json!(format!("key{n}"));
        s.ok(BOB, "request.checked", bound(&new, p)).await;
    }
    first["key"] = json!("key1");
    s.ok(BOB, "request.checked", bound(&new, first.clone()))
        .await;
    first["note"] = json!("changed");
    s.expect(409, BOB, "request.checked", bound(&new, first))
        .await;
    s.expect(409, DECIDE, "request.close", choice(&stale, 20))
        .await;
    let v = s.inspect_request(&id).await;
    assert_eq!(v["findings_total"], 7);
    assert_eq!(v["records"].as_array().unwrap().len(), 6);
    for (field, val) in [("attempt", 2), ("findings", 5), ("findings", 8)] {
        let mut bad = choice(&v, 20);
        bad[field] = json!(val);
        s.expect(409, DECIDE, "request.close", bad).await;
    }
    let mut req = choice(&v, 20);
    req["proof"] = json!("protected");
    s.ok(DECIDE, "request.retry", req.clone()).await;
    s.stop().await;
    let s = d.resume().await;
    s.ok(DECIDE, "request.retry", req.clone()).await;
    req["proof"] = json!("ordered");
    s.expect(409, DECIDE, "request.retry", req).await;
    let v = s.inspect_request(&id).await;
    assert_eq!(v["attempt"], 2);
    let close = choice(&v, 21);
    for _ in 0..2 {
        s.ok(DECIDE, "request.close", close.clone()).await;
    }
    assert_eq!(
        d.count(
            "room/em.db",
            "SELECT COUNT(*) FROM obligation_events WHERE event='retried'"
        ),
        1
    );
    assert_eq!(
        d.count("room/meta.db", "SELECT COUNT(*) FROM decision_audit"),
        2
    );
}

#[tokio::test]
async fn r15_and_key_namespaces() {
    isolate!(r15_and_key_namespaces);
    let d = Pair::new();
    let s = d.durable().await;
    let (a, b) = s.provision().await;
    let id = s.accepted(&a, &b).await;
    let mut done = answer("done", &id);
    done["id"] = json!("msg_DONE1234567");
    let first = s.ok(BOB, "message.send", bound(&b, done.clone())).await;
    let second = s.ok(BOB, "message.send", bound(&b, done.clone())).await;
    assert_eq!(first["id"], second["id"]);
    assert_eq!(second["repeat"], true);
    done["parts"][0]["text"] = json!("different");
    let (status, reply) = s
        .http(RPC, BOB, &frame(4, "message.send", bound(&b, done)))
        .await;
    assert_eq!(status, 200);
    assert_eq!(reply["error"]["data"]["name"], "conflict");
    assert_eq!(
        d.count(
            "room/em.db",
            "SELECT count(*) FROM obligation_events WHERE event='answered'"
        ),
        1
    );
    let query = frame(2, "session.state", bound(&a, json!({"state":"working"})));
    let key = "Idempotency-Key: op_1234567890\r\n";
    assert_eq!(s.http_header(RPC, ALICE, &query, key).await.0, 200);
    assert_eq!(
        s.http_header(RPC, ALICE, &query, &key.repeat(2)).await.0,
        403
    );
    let p = frame(
        3,
        "session.state",
        bound(&a, json!({"state":"working","operation_id":op(20)})),
    );
    assert_eq!(s.http_header(RPC, ALICE, &p, key).await.0, 409);
    s.expect(
        403,
        OTHER,
        "session.state",
        bound(
            &a,
            json!({"state":"working","operation_id":"op_1234567890"}),
        ),
    )
    .await;
    let path = format!(
        "/v0.3/rooms/room_a/sessions/{}/evict",
        b["session_id"].as_str().unwrap()
    );
    assert_eq!(
        s.http_header(&path, OWNER, "{}", "Idempotency-Key: op_1234567891\r\n")
            .await
            .0,
        200
    );
    let next = s
        .ok(
            BOB,
            "session.open",
            json!({"name":"worker","operation_id":op(30)}),
        )
        .await;
    s.ok(
        OWNER,
        "session.evict",
        bound(&b, json!({"operation_id":"op_1234567891"})),
    )
    .await;
    s.ok(BOB, "host.heartbeat", bound(&next, json!({}))).await;
    let mut overflow = vec![];
    for i in 0..257 {
        overflow.push(format!("s{i}"))
    }
    s.expect(
        413,
        BOB,
        "session.open",
        json!({"name":"worker","operation_id":op(31),"tasks_from":overflow}),
    )
    .await;
    s.room.revoke_credential(super::key(BOB)).await.unwrap();
    s.expect(401, BOB, "session.open", worker()).await;
}

#[tokio::test]
async fn r16_lock_unavailability_and_restore_hold() {
    isolate!(r16_lock_unavailability_and_restore_hold);
    let d = Pair::new();
    let s = d.durable().await;
    let (a, _) = s.provision().await;
    assert!(matches!(
        open(&d.path(), OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    let lock = Connection::open(d.path().join("meta.db")).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    s.expect(
        503,
        ALICE,
        "message.send",
        bound(&a, post("inform", "worker", "blocked")),
    )
    .await;
    assert_eq!(s.http("/readyz", "", "").await.0, 503);
    assert_eq!(d.count("room/em.db", "SELECT count(*) FROM messages"), 0);
    lock.execute_batch("ROLLBACK").unwrap();
    drop(lock);
    drop(s);
    let marker = d.path().join("restore_hold");
    fs::write(&marker, "restored").unwrap();
    assert!(matches!(
        open(&d.path(), OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    let closed = Server::start(Room::unavailable(ID)).await;
    assert_eq!(closed.http("/readyz", "", "").await.0, 503);
    let d = Pair::new();
    d.durable().await.stop().await;
    let db = Connection::open(d.path().join("meta.db")).unwrap();
    db.execute("UPDATE activation SET incarnation='foreign'", [])
        .unwrap();
    assert!(matches!(
        open(&d.path(), OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    let missing = d.path().join("em.db");
    fs::rename(&missing, d.path().join("old")).unwrap();
    assert!(matches!(
        open(&d.path(), OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    assert!(!missing.exists());
}

#[tokio::test]
async fn retry_requires_independent_proof_and_current_grant() {
    isolate!(retry_requires_independent_proof_and_current_grant);
    let d = Pair::new();
    let (t, m) = identities(false);
    let s =
        Server::start(Room::open_durable(ID, &d.path(), OpenMode::CreateNew, t, m).unwrap()).await;
    let (id, _, new) = s.interrupted().await;
    let view = s.inspect_request(&id).await;
    let mut req = choice(&view, 20);
    req["proof"] = json!("protected");
    s.expect(403, DECIDE, "request.retry", req.clone()).await;
    s.stop().await;
    let (t, m) = identities(true);
    let s = Server::start(
        Room::with_evidence(ID, &d.path(), OpenMode::Resume, t, m, Evidence).unwrap(),
    )
    .await;
    s.ok(ADMIN, "request.inspect", json!({"id":id})).await;
    for (n, grants) in [(21, json!([])), (22, json!(["lead"]))] {
        s.meta_call(BOB,json!({"operation_id":op(n),"action":"grants","name":"worker","allow_tasks_from":grants})).await;
        s.expect(409, DECIDE, "request.retry", req.clone()).await;
        let v = s.inspect_request(&id).await;
        let mut bad = choice(&v, 20);
        bad["proof"] = json!("protected");
        s.expect(403, DECIDE, "request.retry", bad).await;
    }
    s.ok(
        BOB,
        "session.end",
        bound(&new, json!({"operation_id":op(23)})),
    )
    .await;
    s.ok(
        BOB,
        "session.open",
        json!({"operation_id":op(24),"name":"worker"}),
    )
    .await;
    let mut good = choice(&s.inspect_request(&id).await, 25);
    good["proof"] = json!("ordered");
    s.ok(DECIDE, "request.retry", good).await;
    assert_eq!(
        d.count(
            "room/meta.db",
            "SELECT count(*) FROM decision_audit WHERE proof_kind='quiescent_then_absent'"
        ),
        1
    );
}

#[cfg(feature = "test-clock")]
mod crashes;

#[tokio::test]
async fn r02_lost_retry_barrier_during_prepare() {
    isolate!(r02_lost_retry_barrier_during_prepare);
    struct Withdraw(std::cell::Cell<bool>);
    impl EvidencePolicy for Withdraw {
        fn verify(&self, c: &RetryContext<'_>, reference: &str) -> Option<RetryProof> {
            if self.0.replace(false) {
                Evidence.verify(c, reference)
            } else {
                None
            }
        }
    }
    let d = Pair::new();
    let (t, m) = identities(false);
    let s = Server::start(
        Room::with_evidence(
            ID,
            &d.path(),
            OpenMode::CreateNew,
            t,
            m,
            Withdraw(std::cell::Cell::new(true)),
        )
        .unwrap(),
    )
    .await;
    let (id, _, _) = s.interrupted().await;
    let mut request = choice(&s.inspect_request(&id).await, 30);
    request["proof"] = json!("ordered");
    for _ in 0..2 {
        let (status, response) = s
            .http(RPC, DECIDE, &frame(55, "request.retry", request.clone()))
            .await;
        assert_eq!(status, 409);
        assert_eq!(response["error"]["data"]["reason"], "not_applied");
    }
    assert_eq!(s.inspect_request(&id).await["attempt"], 1);
    assert_eq!(
        d.count("room/meta.db", "SELECT count(*) FROM decision_audit"),
        1
    );
    assert_eq!(
        d.count(
            "room/em.db",
            "SELECT count(*) FROM obligation_events WHERE event='retried'"
        ),
        0
    );
}

#[tokio::test]
async fn r01_r12_competing_opens_and_delayed_replays() {
    isolate!(r01_r12_competing_opens_and_delayed_replays);
    let d = Pair::new();
    let s = d.durable().await;
    for (n, name) in ["worker", "first", "second"].into_iter().enumerate() {
        s.meta_call(BOB, participant(10 + n as u32, name, "agent"))
            .await;
    }
    let call = |n| {
        frame(
            1,
            "session.open",
            json!({"operation_id":op(n),"name":"worker","tasks_from":["second","first"]}),
        )
    };
    let (one, two) = (call(20), call(21));
    let (x, y) = tokio::join!(s.http(RPC, BOB, &one), s.http(RPC, BOB, &two));
    let (f, n) = match (x.0, y.0) {
        (200, 403) => (&x.1["result"], 20),
        (403, 200) => (&y.1["result"], 21),
        _ => panic!("unexpected results: {x:?} {y:?}"),
    };
    let same = json!({"operation_id":op(n),"name":"worker","tasks_from":["first","second"]});
    assert_eq!(&s.ok(BOB, "session.open", same).await, f);
    s.expect(
        403,
        BOB,
        "session.state",
        bound(f, json!({"state":"starting","operation_id":op(22)})),
    )
    .await;
    for (id, text) in [(23, "old"), (24, "current"), (23, "old")] {
        s.ok(
            BOB,
            "session.ref",
            bound(f, json!({"operation_id":op(id),"ref":text})),
        )
        .await;
    }
    s.expect(
        409,
        BOB,
        "session.state",
        bound(f, json!({"operation_id":op(23),"state":"idle"})),
    )
    .await;
    assert_eq!(
        d.count(
            "room/em.db",
            "SELECT count(*) FROM sessions WHERE host_ref='current'"
        ),
        1
    );
    let events = s.room.recent_events().await.unwrap();
    for k in [
        crate::AuditKind::Denied,
        crate::AuditKind::Conflict,
        crate::AuditKind::Replay,
    ] {
        assert!(events.iter().any(|e| e.kind == k));
    }
}

#[tokio::test]
async fn r19_note_quota_and_snapshot_paging() {
    isolate!(r19_note_quota_and_snapshot_paging);
    let d = Pair::new();
    let s = d.durable().await;
    let (id, old, _) = s.interrupted().await;
    let mut note = note_for(&old, &id);
    note["note"] = json!("🪶".repeat(4000));
    let body = note.to_string();
    let append = |n: u32| format!("Idempotency-Key: {}\r\n", op(100 + n));
    let first = s.http_header(NOTES, BOB, &body, &append(0)).await;
    assert_eq!(first.0, 200);
    for n in 1..15 {
        assert_eq!(s.http_header(NOTES, BOB, &body, &append(n)).await.0, 200);
    }
    let page = s.inspect_request(&id).await;
    assert!(page.to_string().len() <= 192 * 1024 && page["next"].is_number());
    let next = json!({"id":id,"after":page["next"],"snapshot":page["snapshot"]});
    let last = s.ok(DECIDE, "request.inspect", next.clone()).await;
    assert!(last["next"].is_null());
    assert_eq!(
        page["records"].as_array().unwrap().len() + last["records"].as_array().unwrap().len(),
        15
    );
    assert_eq!(s.http_header(NOTES, BOB, &body, &append(15)).await.0, 200);
    s.expect(409, DECIDE, "request.inspect", next).await;
    assert_eq!(s.http_header(NOTES, BOB, &body, &append(16)).await.0, 429);
    assert_eq!(s.http_header(NOTES, BOB, &body, &append(0)).await, first);
    assert_eq!(
        d.count("room/meta.db", "SELECT count(*) FROM reconciliation"),
        16
    );
}

#[tokio::test]
async fn r15_answer_replay_preserves_single_completion() {
    isolate!(r15_answer_replay_preserves_single_completion);
    let d = Pair::new();
    let s = d.durable().await;
    let (a, b) = s.provision().await;
    let id = s.send(&a, post("ask", "worker", "question")).await;
    let item = s.take(&b).await;
    s.confirm(&b, &item["items"][0]).await;
    let mut reply = answer("reply", &id);
    reply["id"] = json!("msg_ANSWER123456");
    s.ok(BOB, "message.send", bound(&b, reply.clone())).await;
    assert_eq!(
        s.ok(BOB, "message.send", bound(&b, reply.clone())).await["repeat"],
        true
    );
    s.ok(
        BOB,
        "session.end",
        bound(&b, json!({"operation_id":op(30)})),
    )
    .await;
    s.expect(403, BOB, "message.send", bound(&b, reply)).await;
    assert_eq!(
        d.count(
            "room/em.db",
            "SELECT count(*) FROM obligation_events WHERE event='answered'"
        ),
        1
    );
}

#[tokio::test]
async fn r16_startup_checks_store_identity_and_epoch_high_water() {
    isolate!(r16_startup_checks_store_identity_and_epoch_high_water);
    for corrupt in [
        "PRAGMA user_version=99",
        "UPDATE activation SET next_lease=1",
        "UPDATE epoch_floor SET last_reserved=0",
        "UPDATE activation SET phase='restore_hold'",
    ] {
        let d = Pair::new();
        let s = d.durable().await;
        s.provision().await;
        s.stop().await;
        let db = Connection::open(d.path().join("meta.db")).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(matches!(
            open(&d.path(), OpenMode::Resume),
            Err(Failure::Unavailable)
        ));
        db.execute_batch("ROLLBACK").unwrap();
        db.execute_batch(corrupt).unwrap();
        drop(db);
        assert!(matches!(
            open(&d.path(), OpenMode::Resume),
            Err(Failure::Unavailable)
        ));
        assert_eq!(
            d.meta()
                .query_row("SELECT count(*) FROM leases", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
    }
    let d = Pair::new();
    d.durable().await.stop().await;
    fs::remove_file(d.0.join("room.activation")).unwrap();
    assert!(matches!(
        open(&d.path(), OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
}

#[tokio::test]
async fn r16_metadata_write_failure_between_commits() {
    isolate!(r16_metadata_write_failure_between_commits);
    let d = Pair::new();
    let s = d.durable().await;
    s.meta_call(BOB, participant(2, "worker", "agent")).await;
    s.stop().await;
    let path = d.path().join("meta.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER stop_writes BEFORE UPDATE ON operations WHEN NEW.state='BrokerApplied'
         BEGIN SELECT RAISE(ABORT,'metadata write fault'); END;",
        )
        .unwrap();
    let s = d.resume().await;
    let mut closed = s
        .room
        .run(|state| Ok(state.changes.subscribe()))
        .await
        .unwrap();
    s.expect(503, BOB, "session.open", worker()).await;
    assert_eq!(s.http("/readyz", "", "").await.0, 503);
    drop(s);
    timeout(DEADLINE, async { while closed.changed().await.is_ok() {} })
        .await
        .unwrap();
    assert_eq!(
        d.count(
            "room/meta.db",
            "SELECT count(*) FROM operations WHERE state='Prepared'"
        ),
        1
    );
    assert_eq!(d.count("room/em.db", "SELECT count(*) FROM sessions"), 1);
    assert!(matches!(
        open(&d.path(), OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    Connection::open(path)
        .unwrap()
        .execute_batch("DROP TRIGGER stop_writes")
        .unwrap();
    let s = d.resume().await;
    assert_eq!(s.ok(BOB, "session.open", worker()).await["lease_epoch"], 1);
    assert_eq!(d.count("room/em.db", "SELECT count(*) FROM sessions"), 1);
    assert!(
        s.room
            .recent_events()
            .await
            .unwrap()
            .iter()
            .any(|e| e.kind == crate::AuditKind::Recovery)
    );
}
mod managed;
