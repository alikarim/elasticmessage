use super::*;

const RECOVERY: &str = "local-recovery";
const FRESH: &str = "fresh-manager";
const CAT: &str = "root/control/catalog.db";
fn config(root: &Path, mode: OpenMode) -> Result<LocalRoomStore, Failure> {
    let mut p = policy();
    if mode == OpenMode::Resume {
        let a = p.rooms.get_mut(ID).unwrap();
        a.administrators.insert(key(FRESH), "owner".into());
        for (k, v) in [(ALICE, "fresh-a"), (BOB, "fresh-b"), (DECIDE, "fresh-op")] {
            a.tokens.insert(key(v), a.tokens[&key(k)].clone());
            a.scopes.insert(key(v), a.scopes[&key(k)]);
        }
        a.operators.insert(key("fresh-op"), DECIDE.into());
        a.evidence = Some(|| Box::new(Evidence));
    }
    LocalRoomStore::open_with_recovery(root, mode, p, Limits::default(), key(RECOVERY))
}
async fn ctl(s: &Server, r: &Receipt, token: &str, v: Value) -> u16 {
    s.http_header(REG, token, &v.to_string(), &header(r))
        .await
        .0
}
async fn code(s: &Server, r: &Receipt, token: &str, method: &str, v: Value) -> u16 {
    s.http_header(RPC, token, &frame(2, method, v), &header(r))
        .await
        .0
}
async fn setup(root: &Path) -> (LocalRoomStore, Server, Receipt, Value, Value) {
    let store = config(root, OpenMode::CreateNew).unwrap();
    let r = create(&store, ID).await;
    let s = listener(&store).await;
    assert_eq!(
        ctl(&s, &r, ALICE, participant(1, "lead", "agent")).await,
        200
    );
    assert_eq!(
        ctl(&s, &r, BOB, participant(2, "worker", "agent")).await,
        200
    );
    assert_eq!(ctl(&s,&r,BOB,json!({"action":"grants","name":"worker","operation_id":op(3),"allow_tasks_from":["lead"]})).await,200);
    let a = rpc(
        &s,
        &r,
        ALICE,
        "session.open",
        json!({"operation_id":op(5),"name":"lead"}),
    )
    .await;
    let b = rpc(&s, &r, BOB, "session.open", worker()).await;
    (store, s, r, a, b)
}
async fn backup(store: &LocalRoomStore) -> String {
    store
        .backup(key(RECOVERY), ID.into(), op(100), 1)
        .await
        .unwrap()
        .inventory
        .unwrap()
}
async fn restore(store: &LocalRoomStore, cut: &str) -> Result<Receipt, Failure> {
    store
        .restore(key(RECOVERY), ID.into(), op(101), 1, cut.into())
        .await
}
async fn review(store: &LocalRoomStore, r: &Receipt) -> Vec<RecoveryItem> {
    let page = store
        .recovery_items(key(FRESH), ID.into(), r.incarnation.clone())
        .await
        .unwrap();
    assert!(!page.is_empty());
    store
        .acknowledge_recovery(key(FRESH), ID.into(), r.incarnation.clone(), page.clone())
        .await
        .unwrap();
    assert_eq!(
        store
            .acknowledge_recovery(key(FRESH), ID.into(), r.incarnation.clone(), page.clone())
            .await,
        Err(Failure::Conflict)
    );
    page
}
async fn wait_for_shutdown(root: &Path) {
    // Dropping the listener schedules cancellation. Wait for the actual
    // release of the exclusive catalog owner, not an arbitrary poll count.
    let lock = fs::File::open(root).unwrap();
    timeout(DEADLINE, async {
        while let Err(e) = lock.try_lock() {
            assert!(matches!(e, std::fs::TryLockError::WouldBlock));
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
async fn fixture(root: &Path) -> (LocalRoomStore, Server, Receipt, Value, Value, String) {
    let (store, s, r, a, b) = setup(root).await;
    let id = rpc(
        &s,
        &r,
        ALICE,
        "message.send",
        bound(&a, post("task", "worker", "original")),
    )
    .await["id"]
        .clone();
    let view = rpc(&s, &r, DECIDE, "request.inspect", json!({"id":id})).await;
    assert_eq!(
        store.backup(key(MANAGER), ID.into(), op(100), 1).await,
        Err(Failure::Denied)
    );
    let cut = backup(&store).await;
    let take = rpc(
        &s,
        &r,
        BOB,
        "delivery.take",
        bound(&b, json!({"point":"idle"})),
    )
    .await;
    rpc(
        &s,
        &r,
        BOB,
        "delivery.confirm",
        bound(&b, json!({"receipt":[take["items"][0]["receipt"]]})),
    )
    .await;
    rpc(
        &s,
        &r,
        BOB,
        "message.send",
        bound(&b, answer("accept", &id)),
    )
    .await;
    rpc(&s, &r, BOB, "message.send", bound(&b, answer("done", &id))).await;
    let later = rpc(
        &s,
        &r,
        ALICE,
        "message.send",
        bound(&a, post("task", "worker", "later")),
    )
    .await["id"]
        .clone();
    assert_eq!(
        ctl(&s, &r, BOB, participant(9, "extra", "agent")).await,
        200
    );
    rpc(
        &s,
        &r,
        BOB,
        "session.open",
        json!({"name":"extra","operation_id":op(10)}),
    )
    .await;
    (store, s, r, view, later, cut)
}

#[tokio::test]
async fn b02_b05_b06_b07_b08_b09_rollback_after_task_completion() {
    let d = Pair::new();
    let root = d.0.join("root");
    let (store, s, r, view, later, cut) = fixture(&root).await;
    let id = view["id"].clone();
    let mut ws = socket(&s, &r).await;
    let suspended = restore(&store, &cut).await.unwrap();
    assert_eq!(suspended.state, "suspended");
    assert_ne!(suspended.incarnation, r.incarnation);
    assert_eq!(restore(&store, &cut).await.unwrap(), suspended);
    assert_eq!(
        restore(&store, "cut_0123456789").await,
        Err(Failure::Conflict)
    );
    assert!(!matches!(
        timeout(DEADLINE, ws.next()).await.unwrap(),
        Some(Ok(tokio_tungstenite::tungstenite::Message::Text(_)))
    ));
    assert!(permit(&store, &r).await.is_err());
    assert_eq!(
        store
            .change(key(MANAGER), ID.into(), change(103, 2, Transition::Resume))
            .await,
        Err(Failure::Denied)
    );
    drop(ws);
    drop(s);
    drop(store);
    wait_for_shutdown(&root).await;
    let store = config(&root, OpenMode::Resume).unwrap();
    let resume = || store.change(key(FRESH), ID.into(), change(104, 2, Transition::Resume));
    assert_eq!(resume().await, Err(Failure::Conflict));
    let page = review(&store, &suspended).await;
    assert!(
        page.iter()
            .any(|i| i.message == later && i.reason == "missing")
    );
    assert!(
        page.iter()
            .any(|i| i.message == id && i.reason == "withdrawn")
    );
    let active = resume().await.unwrap();
    let s = listener(&store).await;
    assert_ne!(
        code(&s, &active, ALICE, "participants.list", json!({})).await,
        200
    );
    assert_ne!(
        code(&s, &r, "fresh-a", "participants.list", json!({})).await,
        200
    );
    assert_ne!(
        code(&s, &active, "fresh-b", "session.open", worker()).await,
        200
    );
    assert_ne!(
        ctl(&s, &active, "fresh-a", participant(17, "extra", "agent")).await,
        200
    );
    let a2 = rpc(
        &s,
        &active,
        "fresh-a",
        "session.open",
        json!({"name":"lead","operation_id":op(18)}),
    )
    .await;
    assert!(a2["lease_id"].as_i64().unwrap() > 3);
    let b2 = rpc(
        &s,
        &active,
        "fresh-b",
        "session.open",
        json!({"name":"worker","operation_id":op(19)}),
    )
    .await;
    let empty = rpc(
        &s,
        &active,
        "fresh-b",
        "delivery.take",
        bound(&b2, json!({"point":"idle"})),
    )
    .await;
    assert!(empty.is_null() || empty["items"] == json!([]));
    let (_, reply) = s
        .http_header(
            RPC,
            "fresh-b",
            &frame(2, "request.checked", bound(&b2, check(&id))),
            &header(&active),
        )
        .await;
    assert_eq!(reply["error"]["data"]["name"], "denied");
    let mut dup = post("inform", "worker", "again");
    dup["id"] = later;
    assert_eq!(
        code(&s, &active, "fresh-a", "message.send", bound(&a2, dup)).await,
        409
    );
    assert_eq!(
        code(&s, &active, "fresh-op", "request.close", choice(&view, 20)).await,
        409
    );
    let inspected = || rpc(&s, &active, "fresh-op", "request.inspect", json!({"id":id}));
    let now = inspected().await;
    assert_eq!(now["state"], "uncertain");
    assert_eq!(now["can_task"], false);
    assert_eq!(ctl(&s,&active,"fresh-b",json!({"action":"grants","name":"worker","operation_id":op(21),"allow_tasks_from":["lead"]})).await,200);
    rpc(
        &s,
        &active,
        "fresh-b",
        "session.end",
        bound(&b2, json!({"operation_id":op(22)})),
    )
    .await;
    rpc(
        &s,
        &active,
        "fresh-b",
        "session.open",
        json!({"name":"worker","operation_id":op(23)}),
    )
    .await;
    assert_eq!(
        ctl(&s, &active, "fresh-b", participant(29, "newcomer", "agent")).await,
        200
    );
    let fresh = rpc(
        &s,
        &active,
        "fresh-b",
        "session.open",
        json!({"name":"newcomer","operation_id":op(30)}),
    )
    .await;
    assert!(fresh["lease_epoch"].as_i64().unwrap() > 1);
    let mut retry = choice(&inspected().await, 24);
    retry["proof"] = json!("reversed");
    assert_eq!(
        code(&s, &active, "fresh-op", "request.retry", retry.clone()).await,
        403
    );
    retry["proof"] = json!("protected");
    rpc(&s, &active, "fresh-op", "request.retry", retry.clone()).await;
    rpc(&s, &active, "fresh-op", "request.retry", retry).await;
    assert_eq!(inspected().await["attempt"], 2);
}

#[cfg(feature = "test-clock")]
#[tokio::test]
async fn restore_child() {
    let Some(dir) = std::env::var_os("EM_RESTORE_CHILD") else {
        return;
    };
    let root = Path::new(&dir);
    if !root.exists() {
        let (store, _s, _r, _view, _later, cut) = fixture(root).await;
        restore(&store, &cut).await.unwrap();
    } else {
        let store = config(root, OpenMode::Resume).unwrap();
        if std::env::var_os("EM_R20_RESUME").is_some() {
            let db = Connection::open(root.join("control/catalog.db")).unwrap();
            let text: String = db
                .query_row(
                    "SELECT outcome FROM actions WHERE method='restore'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            let receipt = serde_json::from_str(&text).unwrap();
            review(&store, &receipt).await;
            store
                .change(key(FRESH), ID.into(), change(200, 2, Transition::Resume))
                .await
                .unwrap();
        }
    }
    panic!("missed cut")
}

#[cfg(feature = "test-clock")]
fn crash(d: &Pair, at: &str, boot: i64, resume: bool) {
    let case = format!(
        "{}::restore_child",
        module_path!().split_once("::").unwrap().1
    );
    let clock = d.0.join("clock");
    clock::write_clock(&clock, if boot == 1 { 10000 } else { 500 }, boot);
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", &case, "--nocapture"])
        .env("EM_RESTORE_CHILD", d.0.join("root"))
        .env("EM_RESTORE_CUT", at)
        .env("EM_TEST_CLOCK", clock);
    if resume {
        cmd.env("EM_R20_RESUME", "1")
            .env("EM_STORE_CHILD", "r20")
            .env("EM_STORE_STEP", "2")
            .env("EM_STORE_CUT", at);
    }
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(if resume { 87 } else { 88 }),
        "{at} boot={boot} {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[cfg(feature = "test-clock")]
#[tokio::test]
async fn b01_b04_b08_b09_crash_and_recrash() {
    let mut exits = 0;
    for boot in [1, 2] {
        for at in ["backup_meta", "backup_pair", "backup_commit"] {
            let d = Pair::new();
            crash(&d, at, boot, false);
            exits += 1;
            let root = d.0.join("root");
            let store = config(&root, OpenMode::Resume).unwrap();
            assert_eq!(d.count(CAT, "SELECT count(*) FROM images"), 0);
            assert_eq!(d.count(CAT, "SELECT count(*) FROM copying"), 0);
            assert_eq!(fs::read_dir(root.join("images")).unwrap().count(), 0);
            store.ready().await.unwrap();
        }
        for at in [
            "before_hold",
            "held",
            "before_copy",
            "meta.db",
            "em.db",
            "copy_sync",
            "validated",
            "staged",
            "before_broker",
            "broker",
            "before_floor",
            "before_metadata",
            "metadata",
            "quarantined",
            "unhold",
            "manifest",
            "sealed",
            "before_publish",
            "published",
        ] {
            let d = Pair::new();
            crash(&d, at, 1, false);
            exits += 1;
            let old = slot(&d, ID);
            let root = d.0.join("root");
            if at == "before_hold" {
                assert_eq!(d.count(CAT, "SELECT count(*) FROM restores"), 0);
                let store = config(&root, OpenMode::Resume).unwrap();
                assert_eq!(slot(&d, ID), old);
                store.ready().await.unwrap();
                continue;
            }
            let (inc, cut): (String, String) = d
                .inspect(CAT)
                .query_row("SELECT inc,cut FROM restores", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .unwrap();
            if at != "published" {
                crash(
                    &d,
                    if at == "held" { "before_copy" } else { at },
                    boot,
                    false,
                );
                exits += 1;
            }
            let store = config(&root, OpenMode::Resume).unwrap();
            let receipt = restore(&store, &cut).await.unwrap();
            assert_eq!(receipt.incarnation, inc);
            assert_eq!(receipt.state, "suspended");
            assert_eq!(
                d.count(CAT, "SELECT count(*) FROM restores WHERE phase='published'"),
                1
            );
            assert_eq!(
                d.count(CAT, "SELECT count(*) FROM actions WHERE outcome IS NULL"),
                0
            );
            assert!(d.count(CAT, "SELECT count(*) FROM inventory WHERE reason='missing'") >= 1);
            let path = slot(&d, ID);
            if at != "published" {
                assert_ne!(path, old)
            }
            for (file, sql, n) in [
                (
                    "meta.db",
                    "SELECT count(*) FROM leases WHERE state IN ('online','disconnected')",
                    0,
                ),
                (
                    "em.db",
                    "SELECT count(*) FROM sessions WHERE state<>'gone'",
                    0,
                ),
                (
                    "em.db",
                    "SELECT count(*) FROM obligations WHERE state='uncertain' AND time_unknown AND interrupted",
                    1,
                ),
                (
                    "em.db",
                    "SELECT count(*) FROM deliveries WHERE state IN ('queued','claimed')",
                    0,
                ),
            ] {
                // Inspect without creating WAL sidecars on a sealed slot.
                let uri = format!("file:{}?immutable=1", path.join(file).display());
                let db = Connection::open_with_flags(
                    uri,
                    rusqlite::OpenFlags::SQLITE_OPEN_URI
                        | rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                .unwrap();
                assert_eq!(
                    db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(),
                    n,
                    "{at} {file}"
                );
            }
            assert!(permit(&store, &receipt).await.is_err());
            assert!(store.acquire(key("fresh-a"), ID.into(), inc).await.is_err());
        }
        for at in ["pre_intent", "intent", "pre_commit", "committed"] {
            let d = Pair::new();
            crash(&d, "published", 1, false);
            crash(&d, at, boot, true);
            exits += 2;
            let store = config(&d.0.join("root"), OpenMode::Resume).unwrap();
            let r = store
                .change(key(FRESH), ID.into(), change(200, 2, Transition::Resume))
                .await
                .unwrap();
            assert_eq!(r.version, 3);
            assert!(
                store
                    .acquire(key("fresh-a"), ID.into(), r.incarnation)
                    .await
                    .is_ok()
            );
        }
    }
    assert_eq!(exits, 94);
}

#[tokio::test]
async fn b01_b03_pinned_wal_and_withdrawn_items() {
    let d = Pair::new();
    let (store, s, r, a, b) = setup(&d.0.join("root")).await;
    let reader = Connection::open(slot(&d, ID).join("em.db")).unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM messages;")
        .unwrap();
    for kind in ["ask", "inform", "task"] {
        rpc(
            &s,
            &r,
            ALICE,
            "message.send",
            bound(&a, post(kind, "worker", kind)),
        )
        .await;
    }
    rpc(
        &s,
        &r,
        BOB,
        "delivery.take",
        bound(&b, json!({"point":"idle"})),
    )
    .await;
    let cut = backup(&store).await;
    assert_eq!(
        reader
            .query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(reader);
    let r = restore(&store, &cut).await.unwrap();
    assert_eq!(
        d.count(
            CAT,
            "SELECT count(*) FROM inventory WHERE reason='withdrawn'"
        ),
        3
    );
    assert_eq!(
        d.count(
            CAT,
            "SELECT count(*) FROM restores WHERE json_extract(counts,'$[2]')=1"
        ),
        1
    );
    let db = Connection::open(slot(&d, ID).join("em.db")).unwrap();
    assert_eq!(db.query_row("SELECT count(*) FROM obligations WHERE state IN ('uncertain','escalated') AND start_at IS NULL AND outcome_at IS NULL",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(r.version, 2);
}

#[tokio::test]
async fn b04_b08_damage_holds_across_reopens() {
    for damage in ["sidecar", "other_cut", "manifest", "gap"] {
        let d = Pair::new();
        let root = d.0.join("root");
        let (store, s, r, a, _) = setup(&root).await;
        let first = backup(&store).await;
        rpc(
            &s,
            &r,
            ALICE,
            "message.send",
            bound(&a, post("task", "worker", "late")),
        )
        .await;
        let path = root.join("images").join(first.to_ascii_lowercase());
        match damage {
            "sidecar" => fs::write(path.join("em.db-wal"), b"").unwrap(),
            "other_cut" => {
                let second = store
                    .backup(key(RECOVERY), ID.into(), op(102), 1)
                    .await
                    .unwrap()
                    .inventory
                    .unwrap();
                fs::copy(
                    root.join("images")
                        .join(second.to_ascii_lowercase())
                        .join("em.db"),
                    path.join("em.db"),
                )
                .unwrap();
            }
            "manifest" => fs::write(path.with_extension("activation"), b"{}").unwrap(),
            _ => {
                Connection::open(d.0.join(CAT))
                    .unwrap()
                    .execute("DELETE FROM work", [])
                    .unwrap();
            }
        }
        assert_eq!(
            restore(&store, &first).await,
            Err(Failure::Unavailable),
            "{damage}"
        );
        assert!(permit(&store, &r).await.is_err());
        drop(s);
        drop(store);
        wait_for_shutdown(&root).await;
        for _ in 0..2 {
            assert!(matches!(
                config(&root, OpenMode::Resume),
                Err(Failure::Unavailable)
            ))
        }
        assert_eq!(
            d.count(CAT, "SELECT count(*) FROM restores WHERE phase='published'"),
            0
        );
    }
}

#[tokio::test]
async fn b08_full_reference_index_only_blocks_new_messages() {
    isolate!(b08_full_reference_index_only_blocks_new_messages);
    let d = Pair::new();
    let (store, s, r, a, b) = setup(&d.0.join("root")).await;
    assert_eq!(
        ctl(&s, &r, ALICE, participant(51, "reader", "history")).await,
        200
    );
    backup(&store).await;
    let original = rpc(
        &s,
        &r,
        HISTORY,
        "message.send",
        post("inform", "worker", "first"),
    )
    .await;
    let inc = r.incarnation.clone();
    permit(&store, &r)
        .await
        .unwrap()
        .room
        .barrier(move |s| {
            s.registry
                .as_ref()
                .unwrap()
                .directory()?
                .tracker
                .as_ref()
                .unwrap()
                .access(|db| {
                    db.execute(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<65535)
        INSERT INTO work SELECT ?1,printf('msg_%012d',i),?2,'lead','worker',1 FROM n",
        rusqlite::params![ID, inc],
    )?;
                    Ok(())
                })
        })
        .unwrap();
    assert_eq!(d.count(CAT, "SELECT refs FROM floors"), 65536);
    let mut same = post("inform", "worker", "first");
    same["id"] = original["id"].clone();
    assert_eq!(
        rpc(&s, &r, HISTORY, "message.send", same).await["id"],
        original["id"]
    );
    assert_eq!(
        code(
            &s,
            &r,
            HISTORY,
            "message.send",
            post("inform", "worker", "second")
        )
        .await,
        429
    );
    assert_eq!(
        code(
            &s,
            &r,
            ALICE,
            "message.send",
            bound(&a, post("task", "worker", "new"))
        )
        .await,
        429
    );
    rpc(
        &s,
        &r,
        BOB,
        "session.end",
        bound(&b, json!({"operation_id":op(90)})),
    )
    .await;
    rpc(
        &s,
        &r,
        OWNER,
        "session.evict",
        bound(&a, json!({"operation_id":op(93)})),
    )
    .await;
    #[cfg(feature = "test-clock")]
    {
        let next = rpc(
            &s,
            &r,
            BOB,
            "session.open",
            json!({"name":"worker","operation_id":op(94)}),
        )
        .await;
        let clock_file = PathBuf::from(std::env::var_os("EM_TEST_CLOCK").unwrap());
        clock::write_clock(&clock_file, 310_000, 1);
        assert_eq!(
            code(&s, &r, BOB, "host.heartbeat", bound(&next, json!({}))).await,
            403
        );
        let db = Connection::open(slot(&d, ID).join("meta.db")).unwrap();
        let n: i64 = db
            .query_row(
                "SELECT count(*) FROM leases WHERE state='expired'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }
    store
        .revoke(
            key(MANAGER),
            ID.into(),
            op(91),
            1,
            Revocation::Token(key(OTHER)),
        )
        .await
        .unwrap();
    store
        .change(key(MANAGER), ID.into(), change(92, 2, Transition::Suspend))
        .await
        .unwrap();
    assert_eq!(d.count(CAT, "SELECT refs FROM floors"), 65536);
}

#[tokio::test]
async fn b05_later_retirement_and_historical_ownership() {
    let d = Pair::new();
    let (store, s, r, _, _) = setup(&d.0.join("root")).await;
    assert_eq!(
        ctl(&s, &r, ALICE, participant(61, "reader", "history")).await,
        200
    );
    let cut = backup(&store).await;
    assert_eq!(
        ctl(
            &s,
            &r,
            OWNER,
            json!({"action":"retire","name":"reader","operation_id":op(62)})
        )
        .await,
        200
    );
    restore(&store, &cut).await.unwrap();
    let path = slot(&d, ID);
    let m = Connection::open(path.join("meta.db")).unwrap();
    let b = Connection::open(path.join("em.db")).unwrap();
    assert!(m.prepare("SELECT 1 FROM participants WHERE name='reader' AND status='retired' AND generation=2 AND owner_account_id='alice'").unwrap().exists([]).unwrap());
    assert!(
        !b.prepare("SELECT 1 FROM client_projects WHERE name='reader'")
            .unwrap()
            .exists([])
            .unwrap()
    );
}

#[tokio::test]
async fn b08_offline_loss_and_b09_repeat_restore() {
    let d = Pair::new();
    let root = d.0.join("root");
    let (store, s, _, _, later, cut) = fixture(&root).await;
    drop(s);
    drop(store);
    wait_for_shutdown(&root).await;
    let path = slot(&d, ID);
    fs::rename(path, d.0.join("removed")).unwrap();
    assert!(
        LocalRoomStore::open_with_recovery(
            &root,
            OpenMode::Resume,
            policy(),
            Limits::default(),
            key(RECOVERY)
        )
        .is_err()
    );
    let offline = || {
        LocalRoomStore::restore_offline(
            &root,
            policy(),
            Limits::default(),
            key(RECOVERY),
            OfflineRestore {
                room: ID.into(),
                operation: op(101),
                version: 1,
                image: cut.clone(),
            },
        )
    };
    let one = offline().unwrap();
    assert_eq!(offline().unwrap(), one);
    let store = config(&root, OpenMode::Resume).unwrap();
    let items = review(&store, &one).await;
    assert!(
        items
            .iter()
            .any(|i| i.message == later && i.reason == "missing")
    );
    let two = store
        .restore(key(RECOVERY), ID.into(), op(102), 2, cut)
        .await
        .unwrap();
    assert_ne!(one.incarnation, two.incarnation);
    assert_eq!(two.version, 3);
    assert!(
        store
            .acknowledge_recovery(key(FRESH), ID.into(), one.incarnation, items)
            .await
            .is_err()
    );
    assert_eq!(
        d.count(CAT, "SELECT count(*) FROM restores WHERE phase='published'"),
        2
    );
}

#[tokio::test]
async fn b01_pending_cuts_cannot_be_published() {
    for stage in [
        "Prepared",
        "BrokerApplied",
        "MetadataCommitted",
        "Reconciliation",
        "expiry",
    ] {
        let d = Pair::new();
        let (store, _s, r, _, _) = setup(&d.0.join("root")).await;
        let path = slot(&d, ID);
        // Pause the single writer and inject a torn transition in this
        // disposable pair. No competing socket job or startup reconciliation.
        permit(&store,&r).await.unwrap().room.barrier(move |_| {
            let db=Connection::open(path.join("meta.db")).unwrap();
            if stage=="expiry"{
                db.execute("INSERT INTO expiry_targets SELECT (SELECT MIN(seq) FROM operations),session_id,lease_id,lease_epoch FROM leases",[]).unwrap();
            }else{
                db.execute("UPDATE operations SET state=?1,intent=x'01',witness=x'01',
                    result=CASE WHEN ?1='MetadataCommitted' THEN result END,status=CASE WHEN ?1='MetadataCommitted' THEN status END
                    WHERE seq=(SELECT MAX(seq) FROM operations)",[stage]).unwrap();
            }
            Ok(())
        }).unwrap();
        assert!(
            store
                .backup(key(RECOVERY), ID.into(), op(100), 1)
                .await
                .is_err()
        );
        assert_eq!(d.count(CAT, "SELECT count(*) FROM images"), 0);
    }
}
