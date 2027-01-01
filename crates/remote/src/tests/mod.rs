use super::*;
use crate::room::Access;
use em_broker::{Broker, Caller, Open, Page};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub(super) const ID: &str = "room_a";
pub(super) const MESSAGE: &str = "msg_0123456789";
pub(super) const ALICE: &str = "test-alice";
pub(super) const BOB: &str = "test-bob";
pub(super) const READ: &str = "test-reader";
pub(super) const SEND: &str = "test-sender";

pub(super) fn key(secret: &str) -> Credential {
    Credential::bearer(secret).unwrap()
}

pub(super) fn store() -> Broker {
    let broker = Broker::open(Path::new(":memory:")).unwrap();
    let open = Open {
        name: "reviewer".into(),
        host: "fixture".into(),
        project: ID.into(),
        host_ref: Some("local-only".into()),
        tasks_from: vec![],
    };
    let result = broker
        .open_with_reach(
            &Caller::Operator,
            &open,
            (42, 7),
            em_clock::wall().as_secs() as i64,
            Some(&json!({"via":"local","target":"local-only"})),
        )
        .unwrap();
    broker
        .set_state(result["session"].as_str().unwrap(), "idle")
        .unwrap();
    for name in ["alice", "bob"] {
        broker.register_client_route(name, ID).unwrap();
    }
    broker
}

pub(super) fn configured(broker: Broker) -> Room {
    let mut tokens = Tokens::new();
    let mut members = Membership::default();
    for (secret, account, history, read, send, role) in [
        (ALICE, "alice", "alice", true, true, Role::Member),
        (BOB, "bob", "bob", true, true, Role::Owner),
        (READ, "reader", "alice", true, true, Role::Observer),
        (SEND, "alice", "alice", false, true, Role::Member),
        ("wrong-owner", "mallory", "alice", false, true, Role::Member),
        ("expired", "alice", "alice", true, true, Role::Member),
    ] {
        members.roles.insert(account.into(), role);
        tokens.insert(
            key(secret),
            Principal {
                account: account.into(),
                history: Some(history.into()),
                host: Some(format!("host-{account}")),
                read,
                send,
                expires: if secret == "expired" {
                    Duration::ZERO
                } else {
                    em_clock::wall() + Duration::from_secs(300)
                },
            },
        );
    }
    for name in ["alice", "bob"] {
        members.history_owners.insert(name.into(), name.into());
    }
    Room::start(ID, broker, [(42, 7)].into(), tokens, members).unwrap()
}
pub(super) fn fixture() -> Room {
    configured(store())
}
pub(super) fn frame(id: u64, method: &str, params: Value) -> String {
    json!({"v":"em/0.3","id":id,"method":method,"params":params}).to_string()
}
fn note(text: String) -> em_broker::Draft {
    serde_json::from_value(json!({
        "kind": "inform",
        "to": ["reviewer"],
        "parts": [{"type": "text", "text": text}]
    }))
    .unwrap()
}

pub(super) fn ask() -> Value {
    json!({"kind":"ask","id":MESSAGE,"to":["reviewer"],"parts":[{"type":"text","text":"Ready?"}]})
}
pub(super) async fn access(r: &Room, token: &str) -> Access {
    r.login(ID, key(token)).await.unwrap()
}
pub(super) async fn call(r: &Room, a: &Access, method: &str, p: Value) -> Value {
    let reply = r.dispatch(a, frame(1, method, p).as_bytes()).await;
    let value: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(value["id"], 1);
    value
}

#[tokio::test]
async fn authenticate_and_restrict_operations() {
    let room = fixture();
    for t in ["unknown", "expired"] {
        assert!(matches!(
            room.login(ID, key(t)).await,
            Err(Failure::Unauthenticated)
        ));
    }
    assert!(matches!(
        room.login("room_b", key(ALICE)).await,
        Err(Failure::Denied)
    ));
    let reader = access(&room, READ).await;
    let rows = call(
        &room,
        &reader,
        "participants.list",
        json!({"include_reach":true}),
    )
    .await;
    assert_eq!(
        rows["result"],
        json!([{"name":"reviewer","state":"idle","project":ID,"you":false}])
    );
    for t in [READ, "wrong-owner"] {
        let who = access(&room, t).await;
        for (method, p) in [
            ("message.send", ask()),
            ("client.receipt", json!({"id":MESSAGE})),
        ] {
            assert_eq!(
                call(&room, &who, method, p).await["error"]["data"]["name"],
                "denied"
            );
        }
    }
    let sender = access(&room, SEND).await;
    for m in ["participants.list", "messages.list", "changes.wait"] {
        assert_eq!(
            call(&room, &sender, m, json!({})).await["error"]["data"]["name"],
            "denied"
        );
    }
    let owner = access(&room, BOB).await;
    for m in [
        "delivery.take",
        "session.open",
        "session.end",
        "request.checked",
        "request.retry",
        "request.close",
        "host.heartbeat",
        "requests.list",
    ] {
        assert_eq!(
            call(&room, &owner, m, json!({"name":"reviewer"})).await["error"]["data"]["name"],
            "denied"
        );
    }
    for m in [
        "client.open",
        "client.allow",
        "client.close",
        "client.inspect",
        "client.revoke",
        "client.list",
        "anything",
    ] {
        assert_eq!(
            call(&room, &owner, m, json!({})).await["error"]["code"],
            -32601
        );
    }
}

#[tokio::test]
async fn same_message_and_refusal_as_the_broker_with_bound_identity() {
    let room = fixture();
    let sender = access(&room, SEND).await;
    let mut p = ask();
    p["from"] = json!("reviewer");
    p["pid"] = json!(42);
    p["host_id"] = json!("host-bob");
    let value = call(&room, &sender, "message.send", p.clone()).await;
    let direct = room
        .run(|s| {
            let m = s
                .broker
                .client_receipt("alice", ID, MESSAGE)
                .unwrap()
                .unwrap();
            assert_eq!(m.from, "alice");
            Ok(m.value())
        })
        .await
        .unwrap();
    assert_eq!(value["result"]["id"], MESSAGE);
    let replay = call(&room, &sender, "message.send", p.clone()).await;
    assert_eq!(replay["result"]["repeat"], true);
    let receipt = call(
        &room,
        &sender,
        "client.receipt",
        json!({"scope":{"name":"alice","project":ID},"id":MESSAGE}),
    )
    .await;
    assert_eq!(receipt["result"]["message"], direct);
    p["parts"][0]["text"] = json!("changed");
    assert_eq!(
        call(&room, &sender, "message.send", p.clone()).await["error"]["data"]["name"],
        "conflict"
    );
    p["kind"] = json!("task");
    let expected = store()
        .send(
            &Caller::History {
                name: "alice".into(),
                project: ID.into(),
            },
            serde_json::from_value(p.clone()).unwrap(),
            0,
        )
        .unwrap_err();
    let reply = room
        .dispatch(&sender, frame(8, "message.send", p).as_bytes())
        .await;
    assert_eq!(reply.failure, None);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(
        body["error"],
        json!({"code":em_protocol::number(expected.code),"message":expected.why,"data":{"name":expected.code}})
    );
}

#[tokio::test]
async fn receipts_require_exact_scope_and_conceal_foreign_ids() {
    let r = fixture();
    let a = access(&r, ALICE).await;
    let b = access(&r, BOB).await;
    call(&r, &a, "message.send", ask()).await;
    let mut repeated = ask();
    repeated["id"] = json!("msg_012345678A");
    assert_eq!(
        call(&r, &a, "message.send", repeated).await["result"]["id"],
        MESSAGE
    );
    assert_eq!(
        call(&r, &a, "client.receipt", json!({"id":"msg_012345678A"})).await["result"]["message"]["id"],
        MESSAGE
    );
    for scope in [
        json!({"name":"alice","project":ID}),
        json!({"name":"bob","room_id":"wrong"}),
    ] {
        assert_eq!(
            call(
                &r,
                &b,
                "client.receipt",
                json!({"scope":scope,"id":MESSAGE})
            )
            .await["error"]["data"]["name"],
            "denied"
        );
    }
    for id in [MESSAGE, "msg_012345678A", "msg_012345678B"] {
        assert_eq!(
            call(&r, &b, "client.receipt", json!({"id":id})).await["result"],
            json!({"id":id,"state":"absent"})
        );
    }
}

#[tokio::test]
async fn pages_return_whole_messages_in_both_directions() {
    let b = store();
    let who = Caller::History {
        name: "alice".into(),
        project: ID.into(),
    };
    for i in 0..15 {
        let draft = note(format!("{i}{}", "🌿".repeat(7500)));
        b.send(&who, draft, em_clock::wall().as_secs() as i64)
            .unwrap();
    }
    let direct = b.messages(&Caller::Operator, &Page::default()).unwrap();
    let r = configured(b);
    let a = access(&r, READ).await;
    for forward in [true, false] {
        let mut cursor = if forward {
            json!({"after":0})
        } else {
            json!({})
        };
        let mut all = Vec::new();
        for _ in 0..15 {
            let page = call(&r, &a, "messages.list", cursor).await;
            let items = page["result"]["messages"].as_array().unwrap();
            assert!(!items.is_empty() && items.len() < 15);
            assert!(page.to_string().len() < 256 * 1024);
            if forward {
                all.extend_from_slice(items);
                cursor = json!({"after":items.last().unwrap()["seq"]});
            } else {
                all.splice(0..0, items.iter().cloned());
                cursor = json!({"before":items[0]["seq"]});
            }
            if page["result"]["more"] == false {
                break;
            }
        }
        assert_eq!(Value::Array(all), direct["messages"]);
    }
    for p in [
        Page {
            limit: Some(5),
            after: Some(1),
            before: None,
        },
        Page {
            limit: Some(4),
            after: None,
            before: Some(12),
        },
    ] {
        let args = json!({"after":p.after,"before":p.before,"limit":p.limit});
        let expected = r
            .run(move |s| Ok(s.broker.messages(&Caller::Operator, &p).unwrap()))
            .await
            .unwrap();
        assert_eq!(
            call(&r, &a, "messages.list", args).await["result"],
            expected
        );
    }
}
mod network;

#[tokio::test]
async fn receipt_cannot_overtake_a_preceding_frame_on_the_same_socket() {
    let room = fixture();
    let a = room.attach(access(&room, ALICE).await).await.unwrap();
    let send = frame(1, "message.send", ask());
    let query = frame(2, "client.receipt", json!({"id":MESSAGE}));
    // The scheduler may run the second response future first.
    let first = room.dispatch(&a, send.as_bytes());
    let second = room.dispatch(&a, query.as_bytes());
    let check: Value = serde_json::from_str(&second.await.body).unwrap();
    assert_eq!(check["result"]["state"], "unsettled");
    assert!(first.await.failure.is_none());
    assert_eq!(
        call(&room, &a, "client.receipt", json!({"id":MESSAGE})).await["result"]["state"],
        "stored"
    );
}

#[tokio::test]
async fn one_large_message_does_not_prevent_paging() {
    let r = fixture();
    let a = access(&r, ALICE).await;
    let large = format!("https://example.org/{}", "a".repeat(210_000));
    let send = json!({"kind":"inform","to":["reviewer"],"parts":[{"type":"url","url":large}]});
    assert_eq!(
        call(&r, &a, "message.send", send).await["result"]["repeat"],
        false
    );
    call(&r, &a, "message.send", ask()).await;
    let first = call(&r, &a, "messages.list", json!({"after":0})).await;
    let items = first["result"]["messages"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["parts"][0]["url"], large);
    assert_eq!(first["result"]["more"], true);
    let second = call(&r, &a, "messages.list", json!({"after":items[0]["seq"]})).await;
    assert_eq!(second["result"]["messages"][0]["id"], MESSAGE);
    assert_eq!(second["result"]["more"], false);
}

#[tokio::test]
async fn malformed_ambiguous_or_inexact_frames_change_nothing() {
    let r = fixture();
    let a = access(&r, ALICE).await;
    let valid = frame(1, "message.send", ask());
    for invalid in [
        valid.replace("em/0.3", "em/0.4"),
        valid.replacen("{", r#"{"id":9,"#, 1),
        valid.replacen("{", r#"{"method":"messages.list","#, 1),
        valid.replace(r#""id":1"#, r#""id":9007199254740993"#),
        valid.replace(r#""method":"#, r#""from":"bob","method":"#),
        "[]".into(),
    ] {
        let reply = r.dispatch(&a, invalid.as_bytes()).await;
        let value: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(value["error"]["data"]["name"], "invalid");
    }
    assert_eq!(
        call(&r, &a, "messages.list", json!({})).await["result"]["messages"],
        json!([])
    );
}

#[tokio::test]
async fn replacement_and_expiry_cancel_pending_sends() {
    for expire in [false, true] {
        let room = fixture();
        let a = room.attach(access(&room, ALICE).await).await.unwrap();
        let pending = room.dispatch(&a, frame(1, "message.send", ask()).as_bytes());
        if expire {
            // Change only expiry, after the actor has admitted the frame.
            let mut principal = a.principal.clone();
            principal.expires = Duration::ZERO;
            room.run(move |s| {
                s.policy.tokens = Box::new(Tokens::from([(key(ALICE), principal)]));
                Ok(())
            })
            .await
            .unwrap();
            assert_eq!(pending.await.failure, Some(Failure::Unauthenticated));
        } else {
            let _replacement = room.attach(access(&room, ALICE).await).await.unwrap();
            assert_eq!(pending.await.failure, Some(Failure::Denied));
        }
        room.run(|s| {
            assert!(
                s.broker
                    .client_receipt("alice", ID, MESSAGE)
                    .unwrap()
                    .is_none()
            );
            Ok(())
        })
        .await
        .unwrap();
    }
}
