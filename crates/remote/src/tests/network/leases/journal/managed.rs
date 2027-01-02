use super::*;
use std::time::Instant;

const SECOND: &str = "ROOM_A";
const PROVISION: &str = "create-on-local";
const MANAGER: &str = "manage-on-local";
const METRICS: &str = "local-telemetry";

fn policy() -> StorePolicy {
    let mut rooms = std::collections::HashMap::new();
    for id in [ID, SECOND, "room_c"] {
        let (mut tokens, members) = identities(false);
        tokens.0.insert(
            key(HISTORY),
            Principal {
                account: "alice".into(),
                host: None,
                history: Some("reader".into()),
                read: true,
                send: true,
                expires: Duration::MAX,
            },
        );
        let scopes = tokens
            .0
            .keys()
            .map(|k| (k.clone(), tokens.host_scopes(k)))
            .collect();
        let operators = tokens
            .0
            .keys()
            .filter_map(|k| {
                tokens
                    .operator_subject(k)
                    .map(|v| (k.clone(), v.to_owned()))
            })
            .collect();
        rooms.insert(
            id.to_owned(),
            RoomPolicy {
                owner: "owner".into(),
                administrators: [(key(MANAGER), "owner".to_owned())].into(),
                members: members.0,
                tokens: tokens.0,
                scopes,
                operators,
                ..Default::default()
            },
        );
    }
    StorePolicy {
        metrics: key(METRICS),
        provisioners: [(key(PROVISION), "owner".into())].into(),
        rooms,
    }
}
fn at(root: &Path, mode: OpenMode, limits: Limits) -> LocalRoomStore {
    LocalRoomStore::open(root, mode, policy(), limits).unwrap()
}
fn new(d: &Pair) -> LocalRoomStore {
    at(&d.0.join("root"), OpenMode::CreateNew, Limits::default())
}
fn change(n: u32, version: i64, action: Transition) -> Change {
    Change {
        operation_id: op(n),
        expected_version: version,
        action,
        inventory: None,
    }
}
async fn create(s: &LocalRoomStore, id: &str) -> Receipt {
    s.change(key(PROVISION), id.into(), change(1, 0, Transition::Create))
        .await
        .unwrap()
}
async fn permit(s: &LocalRoomStore, r: &Receipt) -> Result<RoomPermit, Failure> {
    s.acquire(key(ALICE), r.room.clone(), r.incarnation.clone())
        .await
}
fn slot(d: &Pair, id: &str) -> PathBuf {
    let slot: String = d
        .inspect("root/control/catalog.db")
        .query_row("SELECT slot FROM rooms WHERE id=?", [id], |r| r.get(0))
        .unwrap();
    d.0.join("root/slots").join(slot)
}
fn header(r: &Receipt) -> String {
    format!("X-EM-Incarnation: {}\r\n", r.incarnation)
}
async fn listener(s: &LocalRoomStore) -> Server {
    Server::listen(Room::unavailable(ID), Some(s.clone())).await
}
async fn rpc(s: &Server, r: &Receipt, token: &str, method: &str, args: Value) -> Value {
    let path = RPC.replace(ID, &r.room);
    let (code, v) = s
        .http_header(&path, token, &frame(1, method, args), &header(r))
        .await;
    assert_eq!(code, 200, "{method} {v}");
    assert!(v.get("result").is_some(), "{method} {v}");
    v["result"].clone()
}
async fn socket(s: &Server, r: &Receipt) -> Socket {
    let mut req = format!("wss://localhost/v0.3/rooms/{}/ws", r.room)
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Authorization", format!("Bearer {ALICE}").parse().unwrap());
    req.headers_mut()
        .insert("X-EM-Incarnation", r.incarnation.parse().unwrap());
    client_async(req, s.connect().await).await.unwrap().0
}

#[tokio::test]
async fn m01_shared_create_and_cold_load() {
    let d = Pair::new();
    let store = new(&d);
    let (a, b) = tokio::join!(create(&store, ID), create(&store, ID));
    assert_eq!(a, b);
    assert_eq!(
        store
            .change(key(ALICE), ID.into(), change(1, 0, Transition::Create))
            .await,
        Err(Failure::Denied)
    );
    assert_eq!(
        store
            .change(key(PROVISION), ID.into(), change(1, 1, Transition::Create))
            .await,
        Err(Failure::Conflict)
    );
    let (x, y) = tokio::join!(permit(&store, &a), permit(&store, &b));
    let (x, y) = (x.unwrap(), y.unwrap());
    assert_eq!(
        x.room.run(|s| Ok(s.epoch.clone())).await,
        y.room.run(|s| Ok(s.epoch.clone())).await
    );
    assert_eq!(store.metrics(key(METRICS)).await.unwrap()["residents"], 1);
    assert_eq!(
        d.count("root/control/catalog.db", "SELECT count(*) FROM actions"),
        1
    );
}

#[tokio::test]
async fn m02_two_sockets_independent_leases_and_rpc() {
    let d = Pair::new();
    let store = new(&d);
    let server = listener(&store).await;
    let (a, b) = (create(&store, ID).await, create(&store, SECOND).await);
    let mut ids = Vec::new();
    for r in [&a, &b] {
        assert_eq!(
            server
                .http_header(
                    &REG.replace(ID, &r.room),
                    ALICE,
                    &participant(1, "lead", "agent").to_string(),
                    &header(r)
                )
                .await
                .0,
            200
        );
        let session = rpc(
            &server,
            r,
            ALICE,
            "session.open",
            json!({"operation_id":op(2),"name":"lead"}),
        )
        .await;
        ids.push(session["session_id"].clone());
    }
    assert_ne!(ids[0], ids[1]);
    let mut x = socket(&server, &a).await;
    let mut y = socket(&server, &b).await;
    for ws in [&mut x, &mut y] {
        write(ws, frame(1, "participants.list", json!({}))).await;
        assert_eq!(read(ws).await["result"][0]["name"], "lead");
    }
    let mut z = socket(&server, &a).await;
    write(&mut z, frame(2, "participants.list", json!({}))).await;
    assert_eq!(read(&mut z).await["id"], 2);
    closed(&mut x, CloseCode::Policy).await;
    store
        .revoke(
            key(MANAGER),
            ID.into(),
            op(3),
            1,
            Revocation::Member("alice".into()),
        )
        .await
        .unwrap();
    assert!(!matches!(
        timeout(DEADLINE, z.next()).await.unwrap(),
        Some(Ok(Message::Text(_)))
    ));
    assert!(matches!(permit(&store, &a).await, Err(Failure::Denied)));
    write(&mut y, frame(3, "participants.list", json!({}))).await;
    assert_eq!(read(&mut y).await["id"], 3);
}

#[tokio::test]
async fn m03_canonical_routes_and_m10_redaction() {
    let d = Pair::new();
    let store = new(&d);
    let s = listener(&store).await;
    let body =
        json!({"action":"create","room":ID,"expected_version":0,"operation_id":op(1)}).to_string();
    let (code, v) = s.http("/v0.3/rooms", PROVISION, &body).await;
    assert_eq!(code, 200, "{v}");
    let a: Receipt = serde_json::from_value(v).unwrap();
    let b = create(&store, SECOND).await;
    assert_ne!(slot(&d, ID), slot(&d, SECOND));
    let h = header(&a);
    let call = frame(1, "participants.list", json!({}));
    for (path, headers) in [
        (RPC.replace(ID, "%72oom_a"), h.clone()),
        (RPC.replace(ID, "room%2Fa"), h.clone()),
        (RPC.into(), header(&b)),
        (RPC.into(), format!("{h}{h}")),
        (RPC.into(), "Origin: http://example.invalid\r\n".into()),
    ] {
        assert_eq!(s.http_header(&path, ALICE, &call, &headers).await.0, 403);
    }
    assert_eq!(s.http("/metrics", ALICE, "").await.0, 403);
    let marker = "synthetic-private-marker";
    for _ in 0..260 {
        assert_eq!(s.http_header(RPC, marker, &call, &h).await.0, 403);
    }
    let m = s.http("/metrics", METRICS, "").await.1;
    assert_eq!(m["counters"]["denied"], 265, "{m}");
    assert_eq!(m["counters"]["stale"], 1);
    assert_eq!(m["residents"], 0);
    assert!(!m.to_string().contains(marker));
    let path = d.0.join("root/control/audit.jsonl");
    timeout(DEADLINE, async {
        while !path.exists() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let log = fs::read_to_string(path).unwrap();
    for text in [marker, ID, &key(marker).0, &op(1), PROVISION] {
        assert!(!log.contains(text));
    }
    let c = serde_json::to_string(&change(2, 1, Transition::Suspend)).unwrap();
    assert_eq!(s.http("/v0.3/rooms/room_a/state", MANAGER, &c).await.0, 200);
}

#[tokio::test]
async fn m04_m05_pins_and_cursor_churn() {
    isolate!(m04_m05_pins_and_cursor_churn);
    let d = Pair::new();
    let limits = Limits {
        workers: 1,
        idle: Duration::ZERO,
        ..Limits::default()
    };
    let store = at(&d.0.join("root"), OpenMode::CreateNew, limits);
    let a = create(&store, ID).await;
    let b = create(&store, SECOND).await;
    let p = permit(&store, &a).await.unwrap();
    assert!(matches!(
        permit(&store, &b).await,
        Err(Failure::RateLimited)
    ));
    let clone = p.room.clone();
    let cursor = clone
        .run(|s| Ok((s.epoch.clone(), s.revision()?)))
        .await
        .unwrap();
    drop(p);
    assert!(matches!(
        permit(&store, &b).await,
        Err(Failure::RateLimited)
    ));
    drop(clone);
    let count = if cfg!(feature = "test-clock") {
        1000
    } else {
        10
    };
    let before = fs::read_dir("/dev/fd").unwrap().count();
    for n in 0..count {
        let r = if n % 2 == 0 { &b } else { &a };
        // An overlapping maintenance pin may temporarily own the last slot.
        let p = timeout(DEADLINE, async {
            loop {
                match permit(&store, r).await {
                    Err(Failure::RateLimited) => tokio::task::yield_now().await,
                    answer => break answer.unwrap(),
                }
            }
        })
        .await
        .unwrap();
        if n % 2 != 0 {
            let next = p
                .room
                .run(|s| Ok((s.epoch.clone(), s.revision()?)))
                .await
                .unwrap();
            assert_eq!(cursor, next);
        }
    }
    #[cfg(feature = "test-clock")]
    assert!(fs::read_dir("/dev/fd").unwrap().count() <= before + 16);
    let _ = before;
}

#[tokio::test]
async fn m07_control_bypasses_all_data_slots() {
    let d = Pair::new();
    let store = LocalRoomStore::without_maintenance(&d.0.join("root"), policy()).unwrap();
    let a = create(&store, ID).await;
    let p = permit(&store, &a).await.unwrap();
    let access = p.room.login(ID, key(ALICE)).await.unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (entered, started) = tokio::sync::oneshot::channel();
    let head = p.room.run(move |_| {
        entered.send(()).unwrap();
        rx.recv().unwrap();
        Ok(())
    });
    started.await.unwrap();
    let mut waiting = Vec::new();
    for _ in 0..64 {
        let access = access.clone();
        waiting.push(p.room.run(move |s| s.check(&access)));
    }
    assert_eq!(p.room.queued(), 64);
    assert_eq!(p.room.run(|_| Ok(())).await, Err(Failure::RateLimited));
    let control = store.clone();
    let task = tokio::spawn(async move {
        control
            .revoke(
                key(MANAGER),
                ID.into(),
                op(2),
                1,
                Revocation::Member("alice".into()),
            )
            .await
    });
    let mut cancel = p.cancel.clone();
    timeout(DEADLINE, cancel.changed()).await.unwrap().unwrap();
    assert_eq!(p.room.run(|_| Ok(())).await, Err(Failure::Denied));
    let start = Instant::now();
    tx.send(()).unwrap();
    head.await.unwrap();
    task.await.unwrap().unwrap();
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(200), "{elapsed:?}");
    for f in waiting {
        assert_eq!(f.await, Err(Failure::Denied));
    }
}

#[tokio::test]
async fn m08_lifecycle_seal_tombstone_and_replay() {
    let d = Pair::new();
    let s = new(&d);
    let r = create(&s, ID).await;
    let p = permit(&s, &r).await.unwrap();
    for (n, act) in [
        Transition::Suspend,
        Transition::Resume,
        Transition::Suspend,
        Transition::Archive,
        Transition::Reopen,
        Transition::Archive,
    ]
    .into_iter()
    .enumerate()
    {
        let c = change(n as u32 + 2, n as i64 + 1, act);
        let old = s.change(key(MANAGER), ID.into(), c.clone()).await.unwrap();
        assert_eq!(s.change(key(MANAGER), ID.into(), c).await, Ok(old.clone()));
        if n == 5 {
            let mut delete = change(8, 7, Transition::Delete);
            delete.inventory = Some("incorrect".into());
            assert_eq!(
                s.change(key(MANAGER), ID.into(), delete.clone()).await,
                Err(Failure::Conflict)
            );
            delete.inventory = old.inventory;
            assert_eq!(
                s.change(key(MANAGER), ID.into(), delete)
                    .await
                    .unwrap()
                    .state,
                "deleted"
            );
        }
    }
    assert!(p.room.run(|_| Ok(())).await.is_err());
    assert_eq!(
        s.change(key(PROVISION), ID.into(), change(9, 0, Transition::Create))
            .await,
        Err(Failure::Conflict)
    );
    assert!(!slot(&d, ID).exists());
}
#[tokio::test]
async fn m09_stopped_import_and_slot_isolation() {
    let d = Pair::new();
    let store = new(&d);
    let v2 = open(&d.path(), OpenMode::CreateNew).unwrap();
    assert!(open(&d.path(), OpenMode::Resume).is_err());
    v2.join().unwrap();
    let r = store
        .import(key(PROVISION), ID.into(), op(1), d.path())
        .await
        .unwrap();
    let path = slot(&d, ID);
    assert!(matches!(
        open(&path, OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    assert!(matches!(
        open(&d.path(), OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    assert!(permit(&store, &r).await.is_ok());
}

#[tokio::test]
async fn m06_socket_budget_cancellation_and_independent_progress() {
    let d = Pair::new();
    let s = new(&d);
    let a = create(&s, ID).await;
    let b = create(&s, SECOND).await;
    let mut sockets = Vec::new();
    for _ in 0..8 {
        sockets.push(permit(&s, &a).await.unwrap());
    }
    assert!(matches!(permit(&s, &a).await, Err(Failure::RateLimited)));
    let other = permit(&s, &b).await.unwrap();
    let pinned = sockets[0].reserve(8 << 20).unwrap();
    assert!(matches!(sockets[1].incoming(), Err(Failure::RateLimited)));
    assert!(other.incoming().is_ok());
    drop(pinned);
    let mut calls = Vec::new();
    for _ in 0..16 {
        calls.push(sockets[1].call(br#"{"method":"delivery.wait"}"#).unwrap());
    }
    assert!(matches!(sockets[1].call(b"{}"), Err(Failure::RateLimited)));
    drop(calls);
    for _ in 0..500 {
        if sockets[1].call(b"{}").is_err() {
            break;
        }
    }
    assert!(sockets[1].call(b"{}").is_err());
    assert!(sockets[1].call(br#"{"method":"session.end"}"#).is_ok());
    assert!(other.call(b"{}").is_ok());
    drop(sockets);
    assert!(permit(&s, &a).await.is_ok());
    assert_eq!(s.metrics(key(METRICS)).await.unwrap()["bytes"], 0);
}

#[tokio::test]
async fn m07_suspension_stops_live_leases_and_queued_calls() {
    let d = Pair::new();
    let store = LocalRoomStore::without_maintenance(&d.0.join("root"), policy()).unwrap();
    let a = create(&store, ID).await;
    let server = listener(&store).await;
    assert_eq!(
        server
            .http_header(
                REG,
                ALICE,
                &participant(1, "lead", "agent").to_string(),
                &header(&a)
            )
            .await
            .0,
        200
    );
    rpc(
        &server,
        &a,
        ALICE,
        "session.open",
        json!({"operation_id":op(2),"name":"lead"}),
    )
    .await;
    let p = permit(&store, &a).await.unwrap();
    let access = p.room.login(ID, key(ALICE)).await.unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (entered, started) = tokio::sync::oneshot::channel();
    let head = p.room.run(move |_| {
        entered.send(()).unwrap();
        rx.recv().unwrap();
        Ok(())
    });
    started.await.unwrap();
    let mut waiting = Vec::new();
    let (tx_started, rx_started) = std::sync::mpsc::channel();
    for _ in 0..64 {
        let access = access.clone();
        let started = tx_started.clone();
        waiting.push(p.room.run(move |s| {
            started.send(()).unwrap();
            s.check(&access)
        }));
    }
    assert_eq!(p.room.queued(), 64);
    let control = store.clone();
    let task = tokio::spawn(async move {
        control
            .change(key(MANAGER), ID.into(), change(3, 1, Transition::Suspend))
            .await
    });
    let mut cancel = p.cancel.clone();
    timeout(DEADLINE, cancel.changed()).await.unwrap().unwrap();
    assert!(p.room.run(|_| Ok(())).await.is_err());
    let start = Instant::now();
    tx.send(()).unwrap();
    head.await.unwrap();
    task.await.unwrap().unwrap();
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(200), "{elapsed:?}");
    for f in waiting {
        assert!(f.await.is_err());
    }
    // Data queued before admission closed must not begin in the gaps
    // between suspension, audit collection and closing the worker.
    assert_eq!(rx_started.try_iter().count(), 0);
    let db = Connection::open(slot(&d, ID).join("meta.db")).unwrap();
    assert_eq!(
        db.query_row("SELECT state FROM leases", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "evicted"
    );
    assert!(matches!(permit(&store, &a).await, Err(Failure::Denied)));
    store
        .change(key(MANAGER), ID.into(), change(4, 2, Transition::Resume))
        .await
        .unwrap();
    assert_eq!(
        rpc(
            &server,
            &a,
            ALICE,
            "session.open",
            json!({"operation_id":op(5),"name":"lead"})
        )
        .await["lease_epoch"],
        2
    );
}

#[cfg(feature = "test-clock")]
#[tokio::test]
async fn m05_live_grace_is_pinned_to_actual_expiry() {
    isolate!(m05_live_grace_is_pinned_to_actual_expiry);
    let d = Pair::new();
    let store = at(
        &d.0.join("root"),
        OpenMode::CreateNew,
        Limits {
            workers: 1,
            idle: Duration::ZERO,
            ..Limits::default()
        },
    );
    let a = create(&store, ID).await;
    let b = create(&store, SECOND).await;
    let server = listener(&store).await;
    assert_eq!(
        server
            .http_header(
                REG,
                ALICE,
                &participant(1, "lead", "agent").to_string(),
                &header(&a)
            )
            .await
            .0,
        200
    );
    rpc(
        &server,
        &a,
        ALICE,
        "session.open",
        json!({"operation_id":op(2),"name":"lead"}),
    )
    .await;
    for (t, expected) in [
        (19999, "online"),
        (20000, "disconnected"),
        (299999, "disconnected"),
    ] {
        clock::write_clock(
            Path::new(&std::env::var_os("EM_TEST_CLOCK").unwrap()),
            10000 + t,
            1,
        );
        assert_eq!(
            rpc(&server, &a, ALICE, "participants.list", json!({})).await[0]["remote"]["presence"],
            expected
        );
        assert!(matches!(
            permit(&store, &b).await,
            Err(Failure::RateLimited)
        ));
    }
    clock::write_clock(
        Path::new(&std::env::var_os("EM_TEST_CLOCK").unwrap()),
        310000,
        1,
    );
    assert_ne!(
        rpc(&server, &a, ALICE, "participants.list", json!({})).await[0]["remote"]["presence"],
        "disconnected"
    );
    timeout(DEADLINE, async {
        loop {
            match permit(&store, &b).await {
                Err(Failure::RateLimited) => tokio::task::yield_now().await,
                answer => break answer.unwrap(),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        rpc(
            &server,
            &a,
            ALICE,
            "session.open",
            json!({"operation_id":op(4),"name":"lead"})
        )
        .await["lease_epoch"],
        2
    );
}

#[tokio::test]
async fn lifecycle_child() {
    let Some(child) = std::env::var_os("EM_STORE_CHILD") else {
        return;
    };
    let root = Path::new(&child);
    let s = at(root, OpenMode::CreateNew, Limits::default());
    let step = std::env::var("EM_STORE_STEP")
        .unwrap()
        .parse::<usize>()
        .unwrap();
    for (i, act) in [
        Transition::Create,
        Transition::Suspend,
        Transition::Archive,
        Transition::Reopen,
        Transition::Resume,
        Transition::Suspend,
        Transition::Archive,
        Transition::Delete,
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = change(i as u32 + 1, i as i64, act);
        if act == Transition::Delete {
            let db = Connection::open(root.join("control/catalog.db")).unwrap();
            c.inventory = Some(
                db.query_row("SELECT seal FROM rooms", [], |r| r.get(0))
                    .unwrap(),
            );
        }
        let who = if i == 0 { PROVISION } else { MANAGER };
        s.change(key(who), ID.into(), c).await.unwrap();
        if i == step {
            if std::env::var("EM_STORE_CUT").as_deref() == Ok("appended") {
                tokio::time::sleep(DEADLINE).await;
            }
            panic!("cut missed");
        }
    }
}
#[tokio::test]
async fn m08_m11_disposition_across_abrupt_exits() {
    let name = format!(
        "{}::lifecycle_child",
        module_path!().split_once("::").unwrap().1
    );
    for (i, act) in [
        Transition::Create,
        Transition::Suspend,
        Transition::Archive,
        Transition::Reopen,
        Transition::Resume,
        Transition::Suspend,
        Transition::Archive,
        Transition::Delete,
    ]
    .into_iter()
    .enumerate()
    {
        let mut cuts = vec!["pre_intent", "intent", "pre_commit", "committed"];
        match act {
            Transition::Create => cuts.extend(["pre_files", "files", "appended"]),
            Transition::Suspend => cuts.push("evicted"),
            Transition::Archive => cuts.push("sealed"),
            _ => {}
        }
        for cut in cuts {
            let d = Pair::new();
            let root = d.0.join("root");
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env("EM_STORE_CHILD", &root)
                .env("EM_STORE_CUT", cut)
                .env("EM_STORE_STEP", i.to_string())
                .output()
                .unwrap();
            assert_eq!(
                out.status.code(),
                Some(87),
                "{i}/{cut} {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let s = at(&root, OpenMode::Resume, Limits::default());
            let mut c = change(i as u32 + 1, i as i64, act);
            if act == Transition::Delete {
                c.inventory = Some(
                    d.inspect("root/control/catalog.db")
                        .query_row("SELECT seal FROM rooms", [], |r| r.get(0))
                        .unwrap(),
                );
            }
            let who = if i == 0 { PROVISION } else { MANAGER };
            let result = s.change(key(who), ID.into(), c.clone()).await.unwrap();
            assert_eq!(result.version, i as i64 + 1);
            assert_eq!(s.change(key(who), ID.into(), c).await.unwrap(), result);
            assert_eq!(
                d.count(
                    "root/control/catalog.db",
                    "SELECT count(*) FROM actions WHERE outcome IS NULL"
                ),
                0
            );
            if cut == "appended" {
                timeout(DEADLINE, async {
                    while d.count("root/control/catalog.db", "SELECT count(*) FROM events") != 0 {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .unwrap();
                let text = fs::read_to_string(root.join("control/audit.jsonl")).unwrap();
                let ids: Vec<_> = text
                    .lines()
                    .map(|s| serde_json::from_str::<Value>(s).unwrap()["event_id"].clone())
                    .collect();
                assert_eq!(ids, vec![json!(1), json!(1)]);
            }
        }
    }
}

#[tokio::test]
async fn m09_unknown_slot_rejected_and_catalog_failure_closes_admission() {
    let d = Pair::new();
    let store = new(&d);
    let a = create(&store, ID).await;
    let b = create(&store, SECOND).await;
    let p = slot(&d, ID);
    let original = d.0.join("original");
    fs::rename(&p, &original).unwrap();
    fs::rename(
        p.with_extension("activation"),
        original.with_extension("activation"),
    )
    .unwrap();
    let rogue = open(&p, OpenMode::CreateNew).unwrap();
    rogue.join().unwrap();
    assert!(matches!(
        permit(&store, &a).await,
        Err(Failure::Unavailable)
    ));
    let active = permit(&store, &b).await.unwrap();
    store.ready().await.unwrap();
    let auth = active.room.login(SECOND, key(ALICE)).await.unwrap();
    fs::rename(d.0.join("root/control/catalog.db"), d.0.join("held.db")).unwrap();
    assert_eq!(store.ready().await, Err(Failure::Unavailable));
    assert!(active.cancel.has_changed().unwrap());
    assert!(active.room.run(move |s| s.check(&auth)).await.is_err());
}

#[tokio::test]
async fn m09_unpublished_v3_and_stopped_v2_are_isolated() {
    let d = Pair::new();
    let store = new(&d);
    let v2 = open(&d.path(), OpenMode::CreateNew).unwrap();
    assert!(
        store
            .import(key(PROVISION), ID.into(), op(1), d.path())
            .await
            .is_err()
    );
    v2.join().unwrap();
    assert_eq!(
        d.count("root/control/catalog.db", "SELECT count(*) FROM rooms"),
        0
    );
    let r = store
        .import(key(PROVISION), ID.into(), op(1), d.path())
        .await
        .unwrap();
    let path = slot(&d, ID);
    let staging = path.with_file_name("staging");
    fs::rename(&path, &staging).unwrap();
    fs::rename(
        path.with_extension("activation"),
        staging.with_extension("activation"),
    )
    .unwrap();
    assert!(matches!(
        open(&staging, OpenMode::Resume),
        Err(Failure::Unavailable)
    ));
    assert!(matches!(
        permit(&store, &r).await,
        Err(Failure::Unavailable)
    ));
}

#[tokio::test]
async fn m08_busy_archive_and_m11_exactly_one_decision_event() {
    let d = Pair::new();
    let store = new(&d);
    let a = create(&store, ID).await;
    let s = listener(&store).await;
    let h = header(&a);
    for (who, p) in [
        (ALICE, participant(1, "lead", "agent")),
        (BOB, participant(2, "worker", "agent")),
        (
            BOB,
            json!({"action":"grants","name":"worker","operation_id":op(3),"allow_tasks_from":["lead"]}),
        ),
    ] {
        assert_eq!(s.http_header(REG, who, &p.to_string(), &h).await.0, 200);
    }
    let lead = rpc(
        &s,
        &a,
        ALICE,
        "session.open",
        json!({"operation_id":op(5),"name":"lead"}),
    )
    .await;
    let debtor = rpc(&s, &a, BOB, "session.open", worker()).await;
    let marker = "body-should-stay-private";
    let id = rpc(
        &s,
        &a,
        ALICE,
        "message.send",
        bound(&lead, post("task", "worker", marker)),
    )
    .await["id"]
        .clone();
    let delivery = rpc(
        &s,
        &a,
        BOB,
        "delivery.take",
        bound(&debtor, json!({"point":"idle"})),
    )
    .await;
    rpc(
        &s,
        &a,
        BOB,
        "delivery.confirm",
        bound(
            &debtor,
            json!({"receipt":[delivery["items"][0]["receipt"]]}),
        ),
    )
    .await;
    rpc(
        &s,
        &a,
        BOB,
        "message.send",
        bound(&debtor, answer("accept", &id)),
    )
    .await;
    let admin = |n, v, action| store.change(key(MANAGER), ID.into(), change(n, v, action));
    admin(2, 1, Transition::Suspend).await.unwrap();
    assert_eq!(
        admin(3, 2, Transition::Archive).await,
        Err(Failure::Conflict)
    );
    admin(4, 2, Transition::Resume).await.unwrap();
    let view = rpc(&s, &a, DECIDE, "request.inspect", json!({"id":id})).await;
    for _ in 0..2 {
        rpc(&s, &a, DECIDE, "request.close", choice(&view, 21)).await;
    }
    admin(5, 3, Transition::Suspend).await.unwrap();
    let log = d.0.join("root/control/audit.jsonl");
    timeout(DEADLINE, async {
        loop {
            let raw = fs::read_to_string(&log).unwrap_or_default();
            if raw.contains("\"kind\":\"close\"") {
                assert_eq!(raw.matches("\"kind\":\"close\"").count(), 1);
                assert_eq!(raw.matches("\"kind\":\"evicted\"").count(), 2);
                for text in [
                    marker,
                    id.as_str().unwrap(),
                    DECIDE,
                    &key(BOB).0,
                    view["snapshot"].as_str().unwrap(),
                ] {
                    assert!(!raw.contains(text));
                }
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn m11_slow_export_and_rotation() {
    use std::os::unix::fs::OpenOptionsExt;
    let d = Pair::new();
    let store = new(&d);
    let dir = d.0.join("root/control");
    let path = dir.join("audit.jsonl");
    fs::create_dir(&path).unwrap();
    create(&store, ID).await;
    timeout(DEADLINE, async {
        loop {
            if store.metrics(key(METRICS)).await.unwrap()["sink_errors"]
                .as_u64()
                .unwrap()
                > 0
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        d.count("root/control/catalog.db", "SELECT count(*) FROM events"),
        1
    );
    let rotated = dir.join("rotate");
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&rotated)
        .unwrap()
        .set_len(4 << 20)
        .unwrap();
    fs::remove_dir(&path).unwrap();
    fs::rename(rotated, &path).unwrap();
    timeout(DEADLINE, async {
        while d.count("root/control/catalog.db", "SELECT count(*) FROM events") > 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(dir.join("audit.1").exists());
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .contains("\"kind\":\"create\"")
    );
}

#[test]
fn m06_low_descriptor_limit() {
    if std::env::var_os("EM_STORE_FD_CASE").is_some() {
        let d = Pair::new();
        let result = LocalRoomStore::open(
            &d.0.join("root"),
            OpenMode::CreateNew,
            policy(),
            Limits::default(),
        );
        assert!(matches!(result, Err(Failure::Unavailable)));
        return;
    }
    let case = format!(
        "{}::m06_low_descriptor_limit",
        module_path!().split_once("::").unwrap().1
    );
    let out = Command::new("/bin/sh")
        .args(["-c", "ulimit -n 64 && exec \"$1\" --exact \"$2\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .arg(case)
        .env("EM_STORE_FD_CASE", "1")
        .output()
        .unwrap();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"));
}

// Reuse one TLS connection across differently cased room IDs. The broker
// receipt must contain only the message accepted by the selected room.
#[tokio::test]
async fn m02_keep_alive_does_not_cache_authority_or_receipts() {
    let d = Pair::new();
    let store = new(&d);
    let s = listener(&store).await;
    let a = create(&store, ID).await;
    let b = create(&store, SECOND).await;
    for r in [&a, &b] {
        for data in [
            participant(1, "reader", "history"),
            participant(2, "worker", "agent"),
        ] {
            let status = s
                .http_header(
                    &REG.replace(ID, &r.room),
                    ALICE,
                    &data.to_string(),
                    &header(r),
                )
                .await
                .0;
            assert_eq!(status, 200);
        }
        rpc(&s, r, ALICE, "session.open", worker()).await;
        let mut draft = post("inform", "worker", &format!("unique-{}", r.room));
        draft["id"] = json!(MESSAGE);
        assert_eq!(
            rpc(&s, r, HISTORY, "message.send", draft).await["id"],
            MESSAGE
        );
    }
    let mut tls = s.connect().await;
    let call = frame(4, "client.receipt", json!({"id":MESSAGE}));
    for (r, connection) in [(&a, "keep-alive"), (&b, "close")] {
        let req = format!(
            "POST /v0.3/rooms/{}/rpc HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {HISTORY}\r\n{}Content-Length: {}\r\nConnection: {connection}\r\n\r\n{call}",
            r.room,
            header(r),
            call.len()
        );
        tls.write_all(req.as_bytes()).await.unwrap();
    }
    let mut data = Vec::new();
    timeout(DEADLINE, tls.read_to_end(&mut data))
        .await
        .unwrap()
        .unwrap();
    let out = String::from_utf8(data).unwrap();
    let replies: Vec<_> = out.split("HTTP/1.1 200 OK").skip(1).collect();
    assert_eq!(replies.len(), 2, "{out}");
    for (i, r) in [ID, SECOND].iter().enumerate() {
        assert!(replies[i].contains(&format!("unique-{r}")));
        assert!(!replies[1 - i].contains(&format!("unique-{r}")));
    }
}

#[tokio::test]
async fn m08_changed_seal_stays_held() {
    let d = Pair::new();
    let s = new(&d);
    create(&s, ID).await;
    s.change(key(MANAGER), ID.into(), change(2, 1, Transition::Suspend))
        .await
        .unwrap();
    s.change(key(MANAGER), ID.into(), change(3, 2, Transition::Archive))
        .await
        .unwrap();
    let p = slot(&d, ID).join("meta.db");
    fs::OpenOptions::new()
        .append(true)
        .open(p)
        .unwrap()
        .set_len(512)
        .unwrap();
    assert_eq!(
        s.change(key(MANAGER), ID.into(), change(4, 3, Transition::Reopen))
            .await,
        Err(Failure::Unavailable)
    );
    assert_eq!(
        d.count(
            "root/control/catalog.db",
            "SELECT count(*) FROM rooms WHERE state='archived'"
        ),
        1
    );
}

#[tokio::test]
async fn m09_recover_pinned_set_before_ready() {
    let d = Pair::new();
    let path = d.0.join("root");
    let s = new(&d);
    let a = create(&s, ID).await;
    let b = create(&s, SECOND).await;
    let server = listener(&s).await;
    for r in [&a, &b] {
        let p = participant(1, "lead", "agent");
        assert_eq!(
            server
                .http_header(&REG.replace(ID, &r.room), ALICE, &p.to_string(), &header(r))
                .await
                .0,
            200
        );
        rpc(
            &server,
            r,
            ALICE,
            "session.open",
            json!({"name":"lead","operation_id":op(2)}),
        )
        .await;
    }
    s.revoke(
        key(MANAGER),
        ID.into(),
        op(3),
        1,
        Revocation::Token(key(BOB)),
    )
    .await
    .unwrap();
    let epoch = permit(&s, &a)
        .await
        .unwrap()
        .room
        .run(|s| Ok(s.epoch.clone()))
        .await
        .unwrap();
    drop(server);
    drop(s);
    timeout(DEADLINE, async {
        loop {
            if fs::File::open(&path).unwrap().try_lock().is_ok() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let limits = Limits {
        workers: 1,
        ..Limits::default()
    };
    assert!(LocalRoomStore::open(&path, OpenMode::Resume, policy(), limits).is_err());
    let resumed = at(&path, OpenMode::Resume, Limits::default());
    assert_eq!(resumed.metrics(key(METRICS)).await.unwrap()["online"], 2);
    let next = permit(&resumed, &a)
        .await
        .unwrap()
        .room
        .run(|s| Ok(s.epoch.clone()))
        .await
        .unwrap();
    assert_ne!(epoch, next);
    assert!(matches!(
        resumed.acquire(key(BOB), ID.into(), a.incarnation).await,
        Err(Failure::Denied)
    ));
    assert!(
        resumed
            .acquire(key(BOB), SECOND.into(), b.incarnation)
            .await
            .is_ok()
    );
}

mod restore;
