//! Each test process owns its em-clock file. Synchronize on worker jobs, not
//! sleeps. The outer socket timeouts are watchdogs only.
use super::*;

const WALL: i64 = 1_700_000_000_000;
pub(super) fn write_clock(path: &Path, elapsed: i64, boot: i64) {
    let tmp = path.with_extension("next");
    fs::write(&tmp, format!("{WALL} {elapsed} 10000 {boot}\n")).unwrap();
    fs::rename(tmp, path).unwrap();
}
fn set(ms: i64) {
    write_clock(
        Path::new(&std::env::var_os("EM_TEST_CLOCK").unwrap()),
        10000 + ms,
        1,
    );
}
pub(super) fn in_child(module: &str, case: &str) -> bool {
    let name = format!("{}::{case}", module.split_once("::").unwrap().1);
    if std::env::var("EM_LEASE_CASE").as_deref() == Ok(name.as_str()) {
        return true;
    }
    let dir = Pair::new();
    let path = dir.0.join("clock");
    write_clock(&path, 10000, 1);
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env("EM_TEST_CLOCK", path)
        .env("EM_LEASE_CASE", &name)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && log.contains("1 passed"),
        "{log}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    false
}

async fn step(s: &Server, ms: i64) {
    set(ms);
    s.room
        .run(move |state| {
            assert_eq!(state.registry.as_ref().unwrap().now_ms, ms + WALL);
            Ok(())
        })
        .await
        .unwrap();
}
async fn online(s: &Server, expected: &str) {
    let list = s.ok(BOB, "participants.list", json!({})).await;
    assert_eq!(list[1]["remote"]["presence"], expected);
}
async fn waiting(s: &Server) {
    timeout(DEADLINE, async {
        while s
            .room
            .run(|state| Ok(state.delivery.receiver_count()))
            .await
            .unwrap()
            == 0
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn r04_r05_partition_and_reconnect_preserve_the_accepted_attempt() {
    isolate!(r04_r05_partition_and_reconnect_preserve_the_accepted_attempt);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    s.ok(BOB, "session.ref", bound(&b, json!({"ref":"thread-one"})))
        .await;
    let id = s.accepted(&a, &b).await;
    let mut old = s.ws(BOB).await.unwrap();
    write(
        &mut old,
        frame(1, "session.state", bound(&b, json!({"state":"working"}))),
    )
    .await;
    assert_eq!(read(&mut old).await["result"], Value::Null);
    step(&s, 19999).await;
    online(&s, "online").await;
    s.ok(ALICE, "host.heartbeat", bound(&a, json!({}))).await;
    let cursor = s.ok(ALICE, "changes.wait", json!({})).await;
    step(&s, 20000).await;
    online(&s, "disconnected").await;
    let next = s.ok(ALICE, "changes.wait", json!({})).await;
    assert_ne!(next["rev"], cursor["rev"]);
    s.deny(BOB, "session.open", json!({"name":"worker"})).await;
    s.deny(BOB, "delivery.take", bound(&b, json!({"point":"idle"})))
        .await;
    step(&s, 20001).await;
    let queued = s.send(&a, post("inform", "worker", "during grace")).await;
    step(&s, 299999).await;
    let mut current = s.ws(BOB).await.unwrap();
    closed(&mut old, CloseCode::Policy).await;
    online(&s, "disconnected").await;
    write(
        &mut current,
        frame(2, "host.heartbeat", bound(&b, json!({}))),
    )
    .await;
    assert_eq!(
        read(&mut current).await["result"]["expires_at_broker_ms"],
        WALL + 599999
    );
    write(&mut current, frame(3, "changes.wait", json!({}))).await;
    let fresh = read(&mut current).await["result"].clone();
    online(&s, "online").await;
    write(
        &mut current,
        frame(4, "requests.list", bound(&b, json!({"after":0,"limit":1}))),
    )
    .await;
    assert_eq!(
        read(&mut current).await["result"]["requests"],
        json!([{"id":id,"attempt":1,"state":"accepted"}])
    );
    write(
        &mut current,
        frame(5, "delivery.take", bound(&b, json!({"point":"working"}))),
    )
    .await;
    let t = read(&mut current).await;
    assert_eq!(t["result"]["items"][0]["id"], queued);
    write(
        &mut current,
        frame(
            6,
            "delivery.confirm",
            bound(&b, json!({"receipt":[t["result"]["items"][0]["receipt"]]})),
        ),
    )
    .await;
    assert!(read(&mut current).await.get("result").is_some());
    write(&mut current, wait(7, &fresh)).await;
    assert_eq!(read(&mut current).await["result"]["changed"], true);
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM sessions WHERE agent='worker'"
        ),
        1
    );
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM obligations WHERE attempt=1 AND state='accepted'"
        ),
        1
    );
}

#[tokio::test]
async fn r03_r04_r06_r11_r19_expiry_and_late_effect_are_independent() {
    isolate!(r03_r04_r06_r11_r19_expiry_and_late_effect_are_independent);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    let id = s.accepted(&a, &b).await;
    // No manual sweep before the call. Equality must work even between ticks.
    set(300000);
    assert_eq!(
        s.deny(BOB, "host.heartbeat", bound(&b, json!({}))).await["reason"],
        "stale_epoch"
    );
    online(&s, "ended").await;
    step(&s, 300001).await;
    s.deny(BOB, "host.heartbeat", bound(&b, json!({}))).await;
    assert_eq!(
        s.http(
            REG,
            ALICE,
            &json!({"action":"register","name":"worker","mode":"agent"}).to_string()
        )
        .await
        .0,
        403
    );
    let replacement = s.open(BOB, "worker").await;
    assert_ne!(b["session_id"], replacement["session_id"]);
    assert_ne!(b["lease_id"], replacement["lease_id"]);
    assert_eq!(replacement["lease_epoch"], 2);
    assert_eq!(s.take(&replacement).await["items"][0]["type"], "check");
    s.deny(BOB, "message.send", bound(&b, answer("done", &id)))
        .await;
    let (code, v) = s
        .http(
            RPC,
            BOB,
            &frame(
                1,
                "message.send",
                bound(&replacement, answer("accept", &id)),
            ),
        )
        .await;
    assert_eq!(code, 200);
    assert_eq!(v["error"]["data"]["name"], "denied");
    let mut stale = check(&id);
    stale["attempt"] = json!(2);
    let (_, v) = s
        .http(
            RPC,
            BOB,
            &frame(2, "request.checked", bound(&replacement, stale)),
        )
        .await;
    assert_eq!(v["error"]["data"]["name"], "not_open");
    let mut finding = check(&id);
    finding["found"] = json!("not_done");
    for _ in 0..2 {
        s.ok(BOB, "request.checked", bound(&replacement, finding.clone()))
            .await;
    }
    assert_eq!(
        s.http(NOTES, BOB, &note_for(&b, &id).to_string()).await.0,
        200
    );
    for method in ["request.retry", "request.close"] {
        s.deny(OWNER, method, json!({"id":id})).await;
    }
    assert_eq!(d.count("em.db", "SELECT COUNT(*) FROM findings"), 1);
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM obligations WHERE state='uncertain' AND attempt=1"
        ),
        1
    );
    assert_eq!(
        d.count("em.db", "SELECT COUNT(*) FROM messages WHERE kind='task'"),
        1
    );
}

#[tokio::test]
async fn r13_wait_rechecks_claim_without_a_cursor_change() {
    isolate!(r13_wait_rechecks_claim_without_a_cursor_change);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    s.send(&a, post("inform", "worker", "one")).await;
    let first = s.take(&b).await;
    let cursor = s.ok(BOB, "changes.wait", json!({})).await;
    let mut ws = s.ws(BOB).await.unwrap();
    write(
        &mut ws,
        frame(1, "delivery.wait", bound(&b, json!({"seconds":20}))),
    )
    .await;
    waiting(&s).await;
    step(&s, 4999).await;
    // Receiver lifetimes may overlap when the wait re-subscribes.
    // Test the claim boundary itself, independent of task scheduling.
    let session = b["session_id"].as_str().unwrap().to_owned();
    s.room
        .run(move |state| {
            assert_eq!(state.registry.as_ref().unwrap().now_ms, WALL + 4999);
            assert!(
                state
                    .broker
                    .pending(&session, false, state.now())
                    .unwrap()
                    .is_none()
            );
            Ok(())
        })
        .await
        .unwrap();
    step(&s, 5000).await;
    assert_eq!(read(&mut ws).await["result"]["pending"], "working");
    assert_eq!(s.ok(BOB, "changes.wait", json!({})).await, cursor);
    step(&s, 5001).await;
    s.confirm(&b, &first["items"][0]).await;
    assert!(s.take(&b).await.is_null());
    s.send(&a, post("inform", "worker", "two")).await;
    let t = s.take(&b).await;
    step(&s, 10000).await;
    let again = s.take(&b).await;
    assert_ne!(again["items"][0]["receipt"], t["items"][0]["receipt"]);
    s.confirm(&b, &t["items"][0]).await;
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM deliveries WHERE state='claimed'"
        ),
        1
    );
    s.ok(
        BOB,
        "delivery.release",
        bound(&b, json!({"receipt":[again["items"][0]["receipt"]]})),
    )
    .await;
    step(&s, 14999).await;
    assert!(s.take(&b).await.is_null());
    step(&s, 15000).await;
    let last = s.take(&b).await;
    assert_eq!(last["items"][0]["id"], t["items"][0]["id"]);
}

#[tokio::test]
async fn r13_person_can_receive_an_older_claim_and_accept_budget_is_fractional() {
    isolate!(r13_person_can_receive_an_older_claim_and_accept_budget_is_fractional);
    let d = Pair::new();
    let (s, a, b) = d.workers().await;
    let mut draft = post("task", "worker", "first");
    draft["expires_in_s"] = json!(6);
    s.send(&a, draft).await;
    let t = s.take(&b).await;
    step(&s, 5000).await;
    let _ = s.take(&b).await;
    step(&s, 7000).await;
    s.confirm(&b, &t["items"][0]).await;
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM deliveries WHERE visible=1 AND recipient='worker'"
        ),
        1
    );
    assert_eq!(
        d.count(
            "em.db",
            "SELECT COUNT(*) FROM obligations WHERE state='uncertain'"
        ),
        1
    );
    let mut draft = post("task", "worker", "second");
    draft["start_within_s"] = json!(6);
    let id = s.send(&a, draft).await;
    step(&s, 8250).await;
    let t = s.take(&b).await;
    let item = t["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == id)
        .unwrap();
    assert_eq!(item["left_ms"], 4750);
    s.confirm(&b, item).await;
    let mut accept = bound(&b, answer("accept", &id));
    accept["id"] = json!("msg_0000000001");
    assert_eq!(
        s.ok(BOB, "message.send", accept.clone()).await["left_ms"],
        4750
    );
    step(&s, 13000).await;
    assert_eq!(s.ok(BOB, "message.send", accept).await["left_ms"], 0);
}

#[tokio::test]
async fn r14_only_strictly_unexpired_leases_receive_restart_grace() {
    isolate!(r14_only_strictly_unexpired_leases_receive_restart_grace);
    for delta in [1000, 299999, 300000, 300001] {
        set(0);
        let d = Pair::new();
        let (s, _, b) = d.workers().await;
        let cursor = s.ok(BOB, "changes.wait", json!({})).await;
        s.stop().await;
        set(delta);
        let s = d.server().await;
        assert_ne!(
            s.ok(BOB, "changes.wait", json!({})).await["epoch"],
            cursor["epoch"]
        );
        if delta < 300000 {
            assert_eq!(
                d.count(
                    "meta.db",
                    "SELECT expires_at_broker_ms FROM leases WHERE host_id='third'"
                ),
                WALL + 300000.max(delta + 20000)
            );
            online(
                &s,
                if delta < 20000 {
                    "online"
                } else {
                    "disconnected"
                },
            )
            .await;
            s.ok(BOB, "host.heartbeat", bound(&b, json!({}))).await;
        } else {
            online(&s, "ended").await;
            s.deny(BOB, "host.heartbeat", bound(&b, json!({}))).await;
        }
        s.stop().await;
    }
}

#[tokio::test]
async fn r14_uncertain_restart_evicts_online_and_disconnected_together() {
    isolate!(r14_uncertain_restart_evicts_online_and_disconnected_together);
    for (elapsed, boot) in [(30000, 0), (30000, 2), (1, 1)] {
        set(0);
        let d = Pair::new();
        let (s, a, b) = d.workers().await;
        s.accepted(&a, &b).await;
        step(&s, 20000).await;
        s.ok(ALICE, "host.heartbeat", bound(&a, json!({}))).await;
        assert_eq!(
            d.count(
                "meta.db",
                "SELECT COUNT(*) FROM leases WHERE state='disconnected'"
            ),
            1
        );
        s.stop().await;
        write_clock(
            Path::new(&std::env::var_os("EM_TEST_CLOCK").unwrap()),
            elapsed,
            boot,
        );
        let s = d.server().await;
        assert_eq!(
            d.count(
                "meta.db",
                "SELECT COUNT(*) FROM leases WHERE state='unknown'"
            ),
            2
        );
        assert_eq!(
            d.count("em.db", "SELECT COUNT(*) FROM sessions WHERE state<>'gone'"),
            0
        );
        assert_eq!(
            d.count(
                "em.db",
                "SELECT COUNT(*) FROM obligations WHERE time_unknown=1 AND state='uncertain'"
            ),
            1
        );
        for (token, f) in [(ALICE, &a), (BOB, &b)] {
            s.deny(token, "host.heartbeat", bound(f, json!({}))).await;
        }
        s.stop().await;
    }
}

#[tokio::test]
async fn r09_r10_revoke_a_pending_delivery_wait() {
    isolate!(r09_r10_revoke_a_pending_delivery_wait);
    for member in [true, false] {
        let d = Pair::new();
        let (s, _, b) = d.workers().await;
        let mut ws = s.ws(BOB).await.unwrap();
        let pending = frame(2, "delivery.wait", bound(&b, json!({"seconds":20})));
        write(&mut ws, pending.clone()).await;
        waiting(&s).await;
        if member {
            s.room.revoke_member("bob".into()).await.unwrap();
        } else {
            s.room.revoke_credential(key(BOB)).await.unwrap();
        }
        closed(&mut ws, CloseCode::Policy).await;
        for method in [
            "delivery.take",
            "host.heartbeat",
            "message.send",
            "messages.list",
        ] {
            assert_eq!(
                s.http(RPC, BOB, &frame(3, method, bound(&b, json!({}))))
                    .await
                    .0,
                if member { 403 } else { 401 }
            );
        }
    }
}

#[tokio::test]
async fn r03_renewal_uses_worker_time_even_when_queued_early() {
    isolate!(r03_renewal_uses_worker_time_even_when_queued_early);
    for applied in [299999, 300000, 300001] {
        set(0);
        let d = Pair::new();
        let (s, _, b) = d.workers().await;
        let access = s.room.login(ID, key(BOB)).await.unwrap();
        step(&s, 299998).await;
        let (ready, at_barrier) = tokio::sync::oneshot::channel();
        let (resume, blocked) = std::sync::mpsc::channel();
        let barrier = s.room.run(move |_| {
            ready.send(()).unwrap();
            blocked.recv_timeout(DEADLINE).unwrap();
            Ok(())
        });
        at_barrier.await.unwrap();
        let call = frame(1, "host.heartbeat", bound(&b, json!({})));
        let response = s.room.dispatch(&access, call.as_bytes());
        set(applied);
        resume.send(()).unwrap();
        barrier.await.unwrap();
        let reply = response.await;
        if applied < 300000 {
            assert!(reply.failure.is_none());
            assert_eq!(
                d.count(
                    "meta.db",
                    "SELECT heartbeat_ms FROM leases WHERE host_id='third'"
                ),
                WALL + applied
            );
        } else {
            assert_eq!(reply.failure, Some(Failure::StaleEpoch));
            assert_eq!(
                d.count("em.db", "SELECT COUNT(*) FROM sessions WHERE state<>'gone'"),
                0
            );
        }
        s.stop().await;
    }
}

#[tokio::test]
async fn r12_r18_grace_blocks_competing_opens_until_fenced_eviction() {
    isolate!(r12_r18_grace_blocks_competing_opens_until_fenced_eviction);
    let d = Pair::new();
    let (s, a, _) = d.workers().await;
    step(&s, 20000).await;
    let first = json!({"name":"lead","operation_id":"op_0000000001"});
    let second = json!({"name":"lead","operation_id":"op_0000000002"});
    tokio::join!(
        s.deny(ALICE, "session.open", first),
        s.deny(OTHER, "session.open", second)
    );
    let mut ws = s.ws(OWNER).await.unwrap();
    let evict = frame(1, "session.evict", bound(&a, json!({})));
    let duplicate = evict.replace("\"lease_epoch\":", "\"lease_epoch\":99,\"lease_epoch\":");
    assert_ne!(duplicate, evict);
    write(&mut ws, duplicate).await;
    assert_eq!(read(&mut ws).await["error"]["data"]["name"], "invalid");
    write(&mut ws, evict.clone()).await;
    assert!(read(&mut ws).await.get("result").is_some());
    let replacement = s.open(OTHER, "lead").await;
    assert_eq!(replacement["lease_epoch"], 2);
    write(&mut ws, evict).await;
    assert_eq!(
        read(&mut ws).await["error"]["data"]["reason"],
        "stale_epoch"
    );
    s.deny(ALICE, "host.heartbeat", bound(&replacement, json!({})))
        .await;
    s.ok(OTHER, "host.heartbeat", bound(&replacement, json!({})))
        .await;
    assert_eq!(d.count("em.db","SELECT COUNT(*) FROM sessions WHERE agent='lead' AND state<>'gone' AND host='second' AND pid_start=2"),1);
}
