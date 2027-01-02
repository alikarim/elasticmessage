use super::*;

fn clock_at(elapsed: i64, boot: i64) {
    let path = PathBuf::from(std::env::var_os("EM_TEST_CLOCK").unwrap());
    clock::write_clock(&path, 10000 + elapsed, boot)
}
async fn invoke(s: &Server, call: &Value) -> (u16, Value) {
    let token = call[0].as_str().unwrap();
    let method = call[1].as_str().unwrap();
    if method == "note" {
        s.http_header(
            NOTES,
            token,
            &call[2].to_string(),
            "Idempotency-Key: op_0000000030\r\n",
        )
        .await
    } else if method == "participants" {
        s.http(REG, token, &call[2].to_string()).await
    } else {
        s.http(RPC, token, &frame(10, method, call[2].clone()))
            .await
    }
}

#[tokio::test]
async fn cut_worker() {
    let Some(path) = std::env::var_os("EM_JOURNAL_TEST_CHILD") else {
        return;
    };
    let room = open(Path::new(&path), OpenMode::Resume).unwrap();
    let call: Value = serde_json::from_str(&std::env::var("EM_JOURNAL_CALL").unwrap()).unwrap();
    if !call.is_null() {
        let s = Server::start(room).await;
        let result = invoke(&s, &call).await;
        panic!("missed fault injection, reply {result:?}")
    }
    panic!("missed recovery cut")
}
fn crash(d: &Pair, cut: &str, call: &Value) {
    let name = format!("{}::cut_worker", module_path!().split_once("::").unwrap().1);
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env("EM_JOURNAL_TEST_CHILD", d.path())
        .env("EM_JOURNAL_TEST_CUT", cut)
        .env("EM_JOURNAL_CALL", call.to_string())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(86),
        "cut {cut} {call}: {} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
const CUTS: [&str; 7] = [
    "before_prepare",
    "prepared",
    "broker_commit",
    "applied",
    "metadata_before_commit",
    "metadata_committed",
    "confirmed",
];

async fn scenario(s: &Server, method: &str) -> Value {
    match method {
        "register" => json!([ALICE, "participants", participant(30, "reader", "history")]),
        "retire" => {
            s.meta_call(ALICE, participant(1, "reader", "history"))
                .await;
            json!([OWNER,"participants",{"action":"retire","name":"reader","operation_id":op(30)}])
        }
        "open" => {
            let (a, b) = s.provision().await;
            s.accepted(&a, &b).await;
            s.ok(BOB, "session.end", bound(&b, json!({"operation_id":op(6)})))
                .await;
            json!([BOB,"session.open",{"name":"worker","operation_id":op(30)}])
        }
        "end" | "evict" | "state" | "ref" => {
            let (_, b) = s.provision().await;
            let mut p = bound(&b, json!({"operation_id":op(30)}));
            if method == "state" {
                p["state"] = json!("idle")
            }
            if method == "ref" {
                p["ref"] = json!("conversation")
            }
            json!([
                if method == "evict" { OWNER } else { BOB },
                format!("session.{method}"),
                p
            ])
        }
        "retry" | "close" | "checked" => {
            let (id, _, new) = s.interrupted().await;
            if method == "checked" {
                return json!([BOB, "request.checked", bound(&new, check(&id))]);
            }
            let mut choice = choice(&s.inspect_request(&id).await, 30);
            if method == "retry" {
                choice["proof"] = json!("protected")
            }
            json!([DECIDE, format!("request.{method}"), choice])
        }
        _ => panic!("unexpected method"),
    }
}

#[tokio::test]
async fn r01_r02_r07_r08_cross_store_cut_matrix() {
    isolate!(r01_r02_r07_r08_cross_store_cut_matrix);
    for method in [
        "open", "end", "evict", "register", "retire", "state", "ref", "retry", "close", "checked",
    ] {
        for cut in CUTS {
            let d = Pair::new();
            let s = d.durable().await;
            let call = scenario(&s, method).await;
            s.stop().await;
            crash(&d, cut, &call);
            if cut == "broker_commit" {
                crash(&d, "recovering", &Value::Null)
            }
            let s = d.resume().await;
            let abort = cut == "prepared" && !matches!(method, "end" | "evict" | "retire");
            let result = invoke(&s, &call).await;
            assert_eq!(
                result.0,
                if abort { 409 } else { 200 },
                "{method} {cut}: {result:?}"
            );
            if method == "open" {
                if abort {
                    let new = s
                        .ok(
                            BOB,
                            "session.open",
                            json!({"operation_id":op(31),"name":"worker"}),
                        )
                        .await;
                    assert_eq!(new["lease_epoch"], 3);
                } else {
                    let v = &result.1["result"];
                    assert_eq!(v["owed"], 1);
                    assert_eq!(v["undecided"], 1);
                    let sid: String = d
                        .inspect("room/em.db")
                        .query_row(
                            "SELECT id FROM sessions WHERE agent='worker' AND state<>'gone'",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap();
                    assert_eq!(v["session_id"], sid);
                }
            }
            if matches!(method, "close" | "retry") {
                assert_eq!(
                    d.count(
                        "room/em.db",
                        "SELECT count(*) FROM obligation_events WHERE cause='operator'"
                    ),
                    i64::from(!abort)
                );
                assert_eq!(
                    d.count("room/meta.db", "SELECT count(*) FROM decision_audit"),
                    1
                );
            }
            s.stop().await;
            let s = d.resume().await;
            assert_eq!(invoke(&s, &call).await, result, "{method} {cut}");
            assert_eq!(
                d.count(
                    "room/meta.db",
                    "SELECT count(*) FROM operations WHERE state NOT IN ('Confirmed','Aborted')"
                ),
                0
            );
            for db in [d.meta(), d.inspect("room/em.db")] {
                assert_eq!(
                    db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
                        .unwrap(),
                    "ok"
                );
                assert!(
                    !db.prepare("PRAGMA foreign_key_check")
                        .unwrap()
                        .exists([])
                        .unwrap()
                );
            }
            s.stop().await;
        }
    }
}

#[tokio::test]
async fn r07_r14_unknown_or_expired_after_proven_open() {
    isolate!(r07_r14_unknown_or_expired_after_proven_open);
    for (ms, boot, live) in [(299999, 1, true), (300000, 1, false), (1, 2, false)] {
        clock_at(0, 1);
        let d = Pair::new();
        let s = d.durable().await;
        let call = scenario(&s, "open").await;
        s.stop().await;
        crash(&d, "broker_commit", &call);
        clock_at(ms, boot);
        crash(&d, "recovering", &Value::Null);
        crash(&d, "metadata_committed", &Value::Null);
        let s = d.resume().await;
        let result = invoke(&s, &call).await;
        let recovered = &result.1["result"];
        assert_eq!(recovered["lease_epoch"], 2);
        assert_eq!(recovered["expires_at_broker_ms"], 1_700_000_300_000i64);
        s.expect(
            if live { 200 } else { 403 },
            BOB,
            "host.heartbeat",
            bound(recovered, json!({})),
        )
        .await;
        assert_eq!(
            d.count(
                "room/em.db",
                "SELECT COUNT(*) FROM sessions WHERE state<>'gone'"
            ),
            if live { 2 } else { 0 }
        );
        s.stop().await;
    }
}

#[tokio::test]
async fn r08_expiry_batch_cuts() {
    isolate!(r08_expiry_batch_cuts);
    for unknown in [false, true] {
        for cut in CUTS
            .into_iter()
            .chain(["expiry_child", "expiry_cleanup", "restarted"])
        {
            if !unknown && cut == "restarted" {
                continue;
            }
            clock_at(0, 1);
            let d = Pair::new();
            let s = d.durable().await;
            let (a, b) = s.provision().await;
            s.accepted(&a, &b).await;
            s.stop().await;
            if unknown {
                clock_at(1, 2)
            } else {
                clock_at(300000, 1)
            }
            crash(&d, cut, &Value::Null);
            for _ in 0..2 {
                let s = d.resume().await;
                assert_eq!(
                    d.count(
                        "room/meta.db",
                        "SELECT COUNT(*) FROM operations WHERE method='system.expire'"
                    ),
                    0
                );
                assert_eq!(
                    d.count("room/meta.db", "SELECT COUNT(*) FROM expiry_targets"),
                    0
                );
                assert_eq!(
                    d.count(
                        "room/em.db",
                        "SELECT COUNT(*) FROM sessions WHERE state<>'gone'"
                    ),
                    0
                );
                assert_eq!(
                    d.count(
                        "room/em.db",
                        "SELECT COUNT(*) FROM obligation_events WHERE event='uncertain'"
                    ),
                    1
                );
                s.stop().await;
            }
        }
    }
}

#[tokio::test]
async fn account_and_room_limits_reserve_stops_and_expiry() {
    isolate!(account_and_room_limits_reserve_stops_and_expiry);
    let d = Pair::new();
    let s = d.durable().await;
    let (a, b) = s.provision().await;
    s.stop().await;
    // Populate terminal receipts offline. Exercise both sides of the actual
    // production thresholds without 65k individual TLS handshakes.
    let fill = |start: i64, end: i64, bob: bool| {
        let db = Connection::open(d.path().join("meta.db")).unwrap();
        db.execute("INSERT INTO operations(room_id,account_key,actor_key,method,operation_id,hash_version,request_hash,prepared_ms,state,binding,status,result)
            WITH RECURSIVE n(i) AS (VALUES(?1) UNION ALL SELECT i+1 FROM n WHERE i<?2)
            SELECT 'room_a',CASE WHEN ?3 THEN (SELECT account_key FROM operations WHERE operation_id=?4)
                ELSE randomblob(32) END,zeroblob(32),'session.state',printf('fill-%d',i),1,zeroblob(32),1,
                'Confirmed',x'01',200,CAST('{\"Success\":null}' AS BLOB) FROM n",
            rusqlite::params![start,end,bob,op(4)]).unwrap();
    };
    fill(1, 16380, true);
    let s = d.resume().await;
    let update = |f: &Value, n| bound(f, json!({"state":"idle","operation_id":op(n)}));
    s.expect(429, BOB, "session.state", update(&b, 50)).await;
    assert_eq!(s.ok(BOB, "session.open", worker()).await, b);
    s.ok(ALICE, "session.state", update(&a, 51)).await;
    s.stop().await;
    fill(16381, 65534 - 6, false);
    let s = d.resume().await;
    s.expect(429, ALICE, "session.state", update(&a, 52)).await;
    let extra = participant(53, "extra", "agent");
    assert_eq!(s.http(REG, ALICE, &extra.to_string()).await.0, 429);
    assert_eq!(
        d.count("room/meta.db", "SELECT count(*) FROM participants"),
        2
    );
    s.ok(
        OWNER,
        "session.evict",
        bound(&b, json!({"operation_id":op(54)})),
    )
    .await;
    clock_at(300000, 1);
    s.expect(403, ALICE, "host.heartbeat", bound(&a, json!({})))
        .await;
    assert_eq!(s.ok(BOB, "session.open", worker()).await, b);
    s.meta_call(ALICE, extra).await;
    assert_eq!(
        d.count("room/meta.db", "SELECT count(*) FROM operations"),
        65536
    );
    assert_eq!(
        d.count(
            "room/meta.db",
            "SELECT count(*) FROM operations WHERE method='system.expire'"
        ),
        0
    );
    assert_eq!(
        d.count("room/meta.db", "SELECT count(*) FROM expiry_targets"),
        0
    );
    assert_eq!(
        d.count(
            "room/meta.db",
            "SELECT count(*) FROM leases WHERE state='expired'"
        ),
        1
    );
}

#[tokio::test]
async fn live_capacity_and_grant_bounds() {
    isolate!(live_capacity_and_grant_bounds);
    let d = Pair::new();
    let s = d.durable().await;
    let mut names = vec![];
    for n in 1..=257 {
        let name = format!("member{n}");
        s.meta_call(ALICE, participant(1000 + n, &name, "agent"))
            .await;
        let args = json!({"name":name,"tasks_from":[],"operation_id":op(2000+n)});
        if n <= 256 {
            s.ok(ALICE, "session.open", args).await;
        } else {
            s.expect(429, ALICE, "session.open", args).await;
        }
        names.push(name);
    }
    assert_eq!(d.count("room/meta.db", "SELECT count(*) FROM leases"), 256);
    let grants = json!({"name":"member1","action":"grants","allow_tasks_from":&names[1..130],"operation_id":op(3000)});
    assert_eq!(s.http(REG, ALICE, &grants.to_string()).await.0, 413);
    s.expect(
        413,
        ALICE,
        "session.open",
        json!({"name":"member257","operation_id":op(3001),"tasks_from":names}),
    )
    .await;
    assert_eq!(
        d.count("room/meta.db", "SELECT count(*) FROM operations"),
        513
    );
}

#[tokio::test]
async fn r16_conflicting_witness_keeps_admission_closed() {
    isolate!(r16_conflicting_witness_keeps_admission_closed);
    for cut in ["broker_commit", "applied", "metadata_committed"] {
        let d = Pair::new();
        let s = d.durable().await;
        let call = scenario(&s, "open").await;
        s.stop().await;
        crash(&d, cut, &call);
        let broker = Connection::open(d.path().join("em.db")).unwrap();
        assert_eq!(
            broker
                .execute(
                    "UPDATE sessions SET host='other' WHERE agent='worker' AND state<>'gone'",
                    []
                )
                .unwrap(),
            1
        );
        drop(broker);
        for _ in 0..2 {
            assert!(matches!(
                open(&d.path(), OpenMode::Resume),
                Err(Failure::Unavailable)
            ));
        }
        assert_eq!(
            d.count(
                "room/em.db",
                "SELECT count(*) FROM sessions WHERE agent='worker'"
            ),
            2
        );
        assert_eq!(
            d.count(
                "room/meta.db",
                "SELECT count(*) FROM operations WHERE state NOT IN ('Aborted','Confirmed')"
            ),
            1
        );
    }
}

#[tokio::test]
async fn r07_reboot_during_reconciliation_preserves_first_cut() {
    isolate!(r07_reboot_during_reconciliation_preserves_first_cut);
    let d = Pair::new();
    let s = d.durable().await;
    let call = scenario(&s, "open").await;
    s.stop().await;
    crash(&d, "broker_commit", &call);
    clock_at(299999, 1);
    crash(&d, "recovering", &Value::Null);
    // The second boot only proves 10,001 ms elapsed. Its lower bound can
    // be below the previous recovery cut, which was already durable.
    clock_at(1, 2);
    let s = d.resume().await;
    let res = invoke(&s, &call).await;
    assert_eq!(res.0, 200);
    s.expect(
        403,
        BOB,
        "host.heartbeat",
        bound(&res.1["result"], json!({})),
    )
    .await;
    assert!(d.count("room/meta.db", "SELECT broker_ms FROM anchor") >= 1_700_000_299_999i64);
    assert_eq!(
        d.count(
            "room/meta.db",
            "SELECT count(*) FROM leases WHERE state='unknown'"
        ),
        2
    );
}

#[tokio::test]
async fn metadata_only_effects_commit_with_their_receipts() {
    isolate!(metadata_only_effects_commit_with_their_receipts);
    for action in ["register", "retire", "grants", "note"] {
        let d = Pair::new();
        let s = d.durable().await;
        let call = match action {
            "register" => json!([BOB, "participants", participant(30, "extra", "agent")]),
            "retire" => {
                s.meta_call(BOB, participant(10, "extra", "agent")).await;
                json!([OWNER,"participants",{"action":"retire","name":"extra","operation_id":op(30)}])
            }
            "grants" => {
                s.provision().await;
                json!([BOB,"participants",{"action":"grants","name":"worker","allow_tasks_from":[],"operation_id":op(30)}])
            }
            _ => {
                let (id, old, _) = s.interrupted().await;
                json!([BOB, "note", note_for(&old, &id)])
            }
        };
        s.stop().await;
        crash(&d, "meta_before_commit", &call);
        assert_eq!(
            d.count(
                "room/meta.db",
                "SELECT count(*) FROM operations WHERE operation_id='op_0000000030'"
            ),
            0
        );
        let (sql, prior, after) = match action {
            "register" => ("SELECT count(*) FROM participants", 0, 1),
            "retire" => (
                "SELECT generation FROM participants WHERE name='extra'",
                1,
                2,
            ),
            "grants" => ("SELECT count(*) FROM allow_tasks_from", 1, 0),
            _ => ("SELECT count(*) FROM reconciliation", 0, 1),
        };
        assert_eq!(d.count("room/meta.db", sql), prior);
        let s = d.resume().await;
        let reply = invoke(&s, &call).await;
        assert_eq!(reply.0, 200);
        assert_eq!(invoke(&s, &call).await, reply);
        assert_eq!(d.count("room/meta.db", sql), after);
    }
}
