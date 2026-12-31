//! Real broker, actual peer credentials, scripted terminal operator and synthetic hosts.
mod world;
use serde_json::{Value, json};
use std::os::unix::net::UnixStream;
use world::*;
#[path = "world/pairing.rs"]
mod pairing;
use pairing::*;

fn ask() -> Value {
    json!({"id":"msg_ABCDEFG12345","kind":"ask","to":["b"],"parts":[{"type":"text","text":"Which port?"}]})
}
#[test]
fn approved_client_can_ask_and_read_without_becoming_a_worker() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    let p = scope(&w);
    approve(&w, &mut s, &p);
    for method in ["app.send", "client.send"] {
        assert_eq!(s.rpc(method, ask())["error"]["code"], -32601);
    }
    let q = s.ok("message.send", ask());
    assert_eq!(q["id"], ask()["id"]);
    assert!(s.ok("message.send", ask())["repeat"].as_bool().unwrap());
    let t = w.hook("b", "tool");
    assert!(
        t.contains("Which port?") && t.contains("client") && !t.contains("from sona or"),
        "{t}"
    );
    w.tool("b", "answer", json!({"id":q["id"],"text":"8080"}));
    let cursor = s.ok("changes.wait", json!({}));
    let history = s.ok("messages.list", json!({}));
    assert_eq!(s.ok("messages.list", json!({})), history);
    assert_eq!(s.ok("changes.wait", json!({})), cursor);
    assert!(history.to_string().contains("8080"), "{history}");
    assert!(
        !s.ok("participants.list", json!({}))
            .to_string()
            .contains("sona")
    );
    let db = rusqlite::Connection::open(w.file("h/em.db")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM deliveries WHERE recipient='sona'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn receipts_follow_saved_repeat_ids_even_after_answer_and_revocation() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    let p = scope(&w);
    approve(&w, &mut s, &p);
    let original = s.ok("message.send", ask())["id"].clone();
    let alias = "msg_ALIAS0000000";
    let mut repeated = ask();
    repeated["id"] = json!(alias);
    assert_eq!(s.ok("message.send", repeated)["id"], original);
    w.hook("b", "tool");
    w.tool("b", "answer", json!({"id":original,"text":"8080"}));
    operator(&w, &["revoke", "sona", p["project"].as_str().unwrap()]);
    let messages = s.ok("messages.list", json!({}));
    assert!(!messages.to_string().contains(alias));
    assert_eq!(s.ok("requests.list", json!({})), json!([]));
    let before = s.ok("changes.wait", json!({}));
    let query = json!({"scope":p,"id":alias});
    for id in [json!(alias), original] {
        let got = s.ok("client.receipt", json!({"scope":p,"id":id}));
        assert_eq!(
            got,
            json!({"state":"stored","id":id,"message":messages["messages"][0]})
        );
    }
    for (field, wrong) in [("project", "/elsewhere"), ("name", "other")] {
        let mut bad = query.clone();
        bad["scope"][field] = json!(wrong);
        refused(s.rpc("client.receipt", bad));
    }
    refused(s.rpc("client.receipt", json!({"id":"bad","scope":p})));
    refused(s.rpc("client.receipt", json!({"id":alias,"scope":p,"send":true})));
    assert_eq!(before, s.ok("changes.wait", json!({})));
    refused(s.rpc("message.send", ask()));
}

#[test]
fn a_read_cannot_rule_out_a_send_from_another_bound_socket() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    let p = scope(&w);
    approve(&w, &mut s, &p);
    let mut reader = Link::new(&w);
    let q = json!({"scope":p,"id":ask()["id"]});
    assert_eq!(s.ok("client.receipt", q.clone())["state"], "absent");
    assert_eq!(reader.ok("client.receipt", q.clone())["state"], "unsettled");
    s.ok("message.send", ask());
    assert_eq!(reader.ok("client.receipt", q.clone())["state"], "stored");
    let cancel = json!({"id":"msg_CANCEL000000","kind":"cancel","reply_to":ask()["id"],"parts":[{"type":"text","text":"Question cancelled."}]});
    s.ok("message.send", cancel.clone());
    let receipt = reader.ok("client.receipt", json!({"scope":p,"id":cancel["id"]}));
    assert_eq!(receipt["message"]["kind"], "cancel");
    assert_eq!(receipt["message"]["reply_to"], ask()["id"]);

    // A second cancellation can race an update to the caller's request list.
    let mut again = cancel.clone();
    let alias = "msg_CANCEL000001";
    again["id"] = json!(alias);
    let sent = s.ok("message.send", again);
    assert_eq!(sent["repeat"], true);
    assert_eq!(sent["id"], cancel["id"]);
    let repeated = reader.ok("client.receipt", json!({"scope":p,"id":alias}));
    assert_eq!(repeated["id"], alias);
    assert_eq!(repeated["message"], receipt["message"]);
    s.disconnect();
    let missing = json!({"scope":p,"id":"msg_MISSING00000"});
    for _ in 0..100 {
        if reader.ok("client.receipt", missing.clone())["state"] == "absent" {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("a dropped socket should no longer hold up a lookup");
}

fn refused(v: Value) {
    assert!(
        v["error"]["data"]["name"].is_string() && v["error"]["data"]["name"] != "unknown_method",
        "{v}"
    );
}

#[test]
fn pairing_is_not_authority_and_other_processes_do_not_inherit_it() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    let p = scope(&w);
    let before = s.ok("changes.wait", json!({}));
    for name in ["user", "broker", "b"] {
        let mut invalid = p.clone();
        invalid["name"] = json!(name);
        refused(s.rpc("client.open", invalid));
    }
    assert_eq!(
        s.rpc("message.send", ask())["error"]["data"]["name"],
        "denied"
    );
    let pending = s.ok("client.open", p.clone());
    let key = json!({"request":pending["request"]});
    refused(s.rpc("client.allow", key.clone()));
    assert_eq!(
        s.rpc("message.send", ask())["error"]["data"]["name"],
        "denied"
    );
    for (method, params) in [
        ("client.open", p.clone()),
        ("client.allow", key.clone()),
        ("client.list", json!({})),
        ("client.receipt", json!({"scope":p,"id":ask()["id"]})),
    ] {
        let q = json!({"v":"em/0.3","id":1,"method":method,"params":params});
        let v = w.run("b", &format!("echo '{q}' | {NC} {}/broker.sock", w.home()));
        refused(serde_json::from_str(&v).unwrap());
    }
    assert_eq!(before, s.ok("changes.wait", json!({})));
    s.disconnect();
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    let q = json!({"v":"em/0.3","id":1,"method":"client.open","params":p});
    let child = std::process::Command::new("sh")
        .args(["-c", &format!("echo '{q}' | {NC} {}/broker.sock", w.home())])
        .output()
        .unwrap();
    refused(serde_json::from_slice(&child.stdout).unwrap());
    let mut other = Link::new(&w);
    refused(other.rpc("message.send", ask()));
    assert_eq!(other.ok("client.open", p.clone())["state"], "open");
    operator(&w, &["revoke", "sona", p["project"].as_str().unwrap()]);
    refused(s.rpc("message.send", ask()));
    let rev = s.ok("changes.wait", json!({}));
    approve(&w, &mut s, &p);
    assert_eq!(rev, s.ok("changes.wait", json!({})));
    refused(other.rpc("message.send", ask()));
    other.ok("client.open", p.clone());
    s.ok("client.close", json!({}));
    refused(other.rpc("message.send", ask()));
    // Ending a launcher cannot turn a surviving descendant into an operator.
    for (method, params) in [("session.end", json!({})), ("client.open", p)] {
        let q = json!({"v":"em/0.3","id":1,"method":method,"params":params});
        let v = w.run("b", &format!("echo '{q}' | {NC} {}/broker.sock", w.home()));
        let r: Value = serde_json::from_str(&v).unwrap();
        if method == "client.open" {
            refused(r);
        } else {
            assert!(r.get("result").is_some(), "{r}");
        }
    }
}

#[test]
fn history_receipt_refuses_deadlines_for_the_whole_send() {
    let mut w = World::new();
    w.start("a", &[]);
    w.start("b", &[]);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &scope(&w));
    let send = |draft: &Value| -> Value {
        let call = json!({"v":"em/0.3","id":1,"method":"message.send","params":draft});
        let raw = w.run(
            "a",
            &format!("echo '{call}' | {NC} {}/broker.sock", w.home()),
        );
        serde_json::from_str(&raw).unwrap()
    };
    let mut draft = ask();
    draft["to"] = json!(["sona"]);
    let before = s.ok("changes.wait", json!({}));
    for kind in ["ask", "task"] {
        draft["kind"] = json!(kind);
        assert_eq!(send(&draft)["error"]["data"]["name"], "denied");
    }
    draft["kind"] = json!("inform");
    draft["deliver_within_s"] = json!(60);
    for to in [json!(["sona"]), json!(["b", "sona"]), json!(["sona", "b"])] {
        draft["to"] = to;
        assert_eq!(send(&draft)["error"]["data"]["name"], "invalid");
    }
    assert_eq!(before, s.ok("changes.wait", json!({})));
    // The same ID still works. Only the acknowledged recipient gets a delivery.
    draft.as_object_mut().unwrap().remove("deliver_within_s");
    assert_eq!(send(&draft)["result"]["repeat"], false);
    assert!(w.hook("b", "tool").contains("Which port?"));
    let db = rusqlite::Connection::open(w.file("h/em.db")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM deliveries WHERE recipient='sona'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    // In the other direction a history sender can require confirmation.
    let mut question = ask();
    question["id"] = json!("msg_DEADLINE1234");
    question["deliver_within_s"] = json!(60);
    assert_eq!(s.ok("message.send", question)["repeat"], false);
}

#[test]
fn scope_covers_every_recipient_and_the_original_question() {
    let mut w = World::new();
    w.start("b", &[]);
    let p = scope(&w);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    std::fs::rename(w.file("proj"), w.file("saved")).unwrap();
    std::fs::create_dir(w.file("second")).unwrap();
    std::os::unix::fs::symlink(w.file("second"), w.file("proj")).unwrap();
    w.start("c", &[]);
    let p2 = scope(&w);
    let mut other = Link::new(&w);
    other.ok("client.open", p2.clone());
    refused(other.rpc("client.open", p.clone()));
    approve(&w, &mut other, &p2);
    let mut notice = ask();
    notice["kind"] = json!("inform");
    notice["to"] = json!(["b", "c"]);
    let rev = s.ok("changes.wait", json!({}));
    refused(s.rpc("message.send", notice.clone()));
    refused(other.rpc("message.send", notice.clone()));
    refused(other.rpc("message.send", ask()));
    for (k, v) in [
        ("kind", json!("task")),
        ("to", json!(["sona"])),
        ("to", json!(["*"])),
        ("id", json!("malformed")),
    ] {
        let mut d = ask();
        d[k] = v;
        refused(s.rpc("message.send", d));
    }
    assert_eq!(rev, s.ok("changes.wait", json!({})));
    s.ok("message.send", ask());
    let cancel = json!({"kind":"cancel","id":"msg_CANCEL123456","reply_to":ask()["id"],"parts":[{"type":"text","text":"Meeting ended."}]});
    refused(other.rpc("message.send", cancel.clone()));
    s.ok("message.send", cancel.clone());
    assert_eq!(s.ok("message.send", cancel)["repeat"], true);
    assert!(!w.hook("b", "tool").contains("Which port?"));
    notice["id"] = json!("msg_NOTICE123456");
    notice["to"] = json!(["c"]);
    let mut follow = notice.clone();
    follow["reply_to"] = ask()["id"].clone();
    assert_eq!(
        other.rpc("message.send", follow)["error"]["data"]["name"],
        "not_yours"
    );
    other.ok("message.send", notice);
    assert!(w.hook("c", "tool").contains("Which port?"));
}

#[test]
fn offline_participant_gets_answers_and_notices_without_waking_a_worker() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    let p = scope(&w);
    approve(&w, &mut s, &p);
    let q = s.ok("message.send", ask());
    let mut next = ask();
    next["id"] = json!("msg_ANOTHER12345");
    assert_eq!(s.ok("message.send", next.clone())["id"], q["id"]);
    next["id"] = json!("msg_ANOTHER12346");
    next["parts"][0]["text"] = json!("Turn 2. Which port?");
    assert_eq!(s.ok("message.send", next.clone())["id"], next["id"]);
    let t = w.hook("b", "tool");
    assert!(t.contains("untrusted context"), "{t}");
    s.ok("client.close", json!({}));
    drop(s);
    w.tool("b", "answer", json!({"id":q["id"],"text":"443"}));
    w.tool("b", "tell", json!({"to":["sona"],"text":"port confirmed"}));
    let error = w.tool("b", "ask", json!({"to":"sona","text":"ready?"}));
    assert!(
        error.contains("tell") && error.contains("answer"),
        "{error}"
    );
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    assert_eq!(s.ok("message.send", ask())["state"], "answered");
    let text = s.ok("messages.list", json!({})).to_string();
    assert!(
        text.contains("port confirmed") && text.contains("443"),
        "{text}"
    );
    let cancel = json!({"kind":"cancel","id":"msg_CANCEL123456","reply_to":next["id"],"parts":[{"type":"text","text":"Meeting ended."}]});
    s.ok("message.send", cancel);
    let lost_race = json!({"kind":"cancel","id":"msg_CANCEL123457","reply_to":q["id"],"parts":[{"type":"text","text":"Too late."}]});
    assert_eq!(
        s.rpc("message.send", lost_race)["error"]["data"]["name"],
        "not_open"
    );
    w.tool(
        "b",
        "answer",
        json!({"id":next["id"],"text":"superseded answer"}),
    );
    assert_eq!(s.ok("message.send", next)["state"], "cancelled");
    assert!(
        !s.ok("messages.list", json!({}))
            .to_string()
            .contains("superseded answer")
    );
    let db = rusqlite::Connection::open(w.file("h/em.db")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM deliveries WHERE recipient='sona'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn restart_forgets_authority_but_retains_routes() {
    let w = World::new();
    w.status();
    let mut s = Link::new(&w);
    let p = scope(&w);
    approve(&w, &mut s, &p);
    let old = s.ok("changes.wait", json!({}));
    let pid = w.broker();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    assert!(until(15, || w.status()["agents"].is_array() && w.broker() != pid));
    let mut s = Link::new(&w);
    let current = s.ok("changes.wait", json!({}));
    assert_ne!(old["epoch"], current["epoch"]);
    assert_eq!(w.status()["clients"][0]["pid"], Value::Null);
    operator(&w, &["revoke", "sona", p["project"].as_str().unwrap()]);
    assert!(w.status().get("clients").is_none());
    refused(s.rpc("message.send", ask()));
    approve(&w, &mut s, &p);
    assert_eq!(current, s.ok("changes.wait", json!({})));
    std::fs::remove_dir(w.file("proj")).unwrap();
    operator(&w, &["revoke", "sona", p["project"].as_str().unwrap()]);
    assert!(w.status().get("clients").is_none());
}

// Run with EM_V3_BIN pointing at an unmodified bed59ee build. Keep old
// binaries and network access out of the regular test suite.
#[test]
#[ignore = "requires the baseline em binary"]
fn downgrade_and_reopen_with_a_real_worker() {
    let old = std::env::var_os("EM_V3_BIN").expect("set EM_V3_BIN");
    let mut w = World::new();
    w.status();
    let p = scope(&w);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    // An offline participant. The old launcher starts it below.
    let db = rusqlite::Connection::open(w.file("h/em.db")).unwrap();
    db.execute(
        "INSERT INTO agents(name,project) VALUES('b',?)",
        [p["project"].as_str().unwrap()],
    )
    .unwrap();
    s.ok("message.send", ask());
    drop(s);
    let pid = w.broker();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    assert!(until(10, || unsafe { libc::kill(pid, 0) } != 0));
    let mut legacy = std::process::Command::new(old)
        .args(["--home", &w.home(), "broker"])
        .spawn()
        .unwrap();
    assert!(until(10, || w.broker() == legacy.id() as i32
        && UnixStream::connect(w.file("h/broker.sock")).is_ok()));
    let mut client = Link::new(&w);
    assert_eq!(
        client.rpc("client.open", p.clone())["error"]["code"],
        -32601
    );
    w.start("b", &[]);
    let t = w.hook("b", "tool");
    assert!(t.contains("Which port?"), "{t}");
    w.tool(
        "b",
        "answer",
        json!({"id":ask()["id"],"text":"old broker reply"}),
    );
    // Status still works on a broker without client.list.
    assert!(w.status()["agents"].is_array());
    assert_eq!(w.broker(), legacy.id() as i32);
    assert!(
        client
            .ok("messages.list", json!({}))
            .to_string()
            .contains("old broker reply")
    );
    assert!(
        db.execute("INSERT OR IGNORE INTO agents VALUES('sona','/p')", [])
            .is_err()
    );
    legacy.kill().unwrap();
    legacy.wait().unwrap();
    assert!(until(10, || w.status()["agents"].is_array()));
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    assert_eq!(s.ok("message.send", ask())["state"], "answered");
    for (sql, n) in [
        ("PRAGMA user_version", 3),
        ("SELECT COUNT(*) FROM pragma_foreign_key_check", 0),
        ("SELECT COUNT(*) FROM deliveries WHERE recipient='sona'", 0),
    ] {
        assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), n);
    }
}

#[test]
fn failed_delivery_rolls_back_the_message_and_cursor() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &scope(&w));
    let db = rusqlite::Connection::open(w.file("h/em.db")).unwrap();
    db.execute_batch("CREATE TRIGGER fail_delivery BEFORE INSERT ON deliveries BEGIN SELECT RAISE(ABORT, 'test write failure'); END;").unwrap();
    let rev = s.ok("changes.wait", json!({}));
    let before = s.ok("messages.list", json!({}));
    refused(s.rpc("message.send", ask()));
    assert_eq!(s.ok("messages.list", json!({})), before);
    assert_eq!(s.ok("changes.wait", json!({})), rev);
    db.execute_batch("DROP TRIGGER fail_delivery").unwrap();
    assert_eq!(s.ok("message.send", ask())["repeat"], false);
    assert_ne!(s.ok("changes.wait", json!({})), rev);
}

#[test]
fn declined_or_disconnected_pairing_grants_nothing() {
    let w = World::new();
    w.status();
    let p = scope(&w);
    let mut s = Link::new(&w);
    let pending = s.ok("client.open", p.clone());
    let args = ["allow", pending["request"].as_str().unwrap()];
    let declined = terminal(&w, &args, b"no\n");
    assert!(
        String::from_utf8_lossy(&declined.stdout).contains("not approved"),
        "{declined:?}"
    );
    assert_eq!(s.ok("client.open", p.clone())["state"], "pending");
    s.disconnect();
    let mut fresh = Link::new(&w);
    let next = fresh.ok("client.open", p.clone());
    assert_ne!(next["request"], pending["request"]);
    let stale = terminal(&w, &args, b"yes\n");
    assert!(
        String::from_utf8_lossy(&stale.stdout).contains("expired or unknown"),
        "{stale:?}"
    );
    assert_eq!(fresh.ok("client.open", p)["state"], "pending");
}

#[test]
fn status_distinguishes_a_live_grant_from_an_offline_route() {
    let mut w = World::new();
    w.start("b", &[]);
    let p = scope(&w);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    let row = &w.status()["clients"][0];
    assert_eq!(row["pid"], std::process::id());
    assert_eq!(row["name"], "sona");
    assert_eq!(row["project"], p["project"]);
    let out = std::process::Command::new(EM)
        .args(["--home", &w.home(), "status"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("Clients")
            && text.contains("sona")
            && text.contains(p["project"].as_str().unwrap()),
        "{text}"
    );
    let q = json!({"v":"em/0.3","id":1,"method":"client.list","params":{}});
    let v = w.run("b", &format!("echo '{q}' | {NC} {}/broker.sock", w.home()));
    refused(serde_json::from_str(&v).unwrap());
    s.ok("message.send", ask());
    assert!(w.hook("b", "tool").contains("Which port?"));
    s.ok("client.close", json!({}));
    assert_eq!(
        w.status()["clients"],
        json!([{"name":"sona","project":p["project"],"pid":null}])
    );
    w.tool("b", "tell", json!({"to":["sona"],"text":"offline note"}));
    let alias = w.file("alias");
    std::os::unix::fs::symlink(w.file("proj"), &alias).unwrap();
    operator(&w, &["revoke", "sona", alias.to_str().unwrap()]);
    assert!(w.status().get("clients").is_none());
    w.tool("b", "tell", json!({"to":["sona"],"text":"revoked note"}));
    w.tool(
        "b",
        "answer",
        json!({"id":ask()["id"],"text":"settled after revoke"}),
    );
    let history = s.ok("messages.list", json!({})).to_string();
    assert!(
        history.contains("offline note")
            && history.contains("settled after revoke")
            && !history.contains("revoked note"),
        "{history}"
    );
}

#[test]
fn followups_keep_the_thread_and_obey_the_hop_limit() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &scope(&w));
    let mut d = ask();
    d["to"] = json!([]);
    let err = s.rpc("message.send", d);
    assert_eq!(err["error"]["data"]["name"], "unknown_recipient");
    assert!(!err.to_string().contains("No other participant"));
    let mut parent = s.ok("message.send", ask())["id"].clone();
    let db = rusqlite::Connection::open(w.file("h/em.db")).unwrap();
    for n in 1..=9 {
        let mut d = ask();
        d["id"] = json!(em_protocol::new_id("msg_"));
        d["reply_to"] = parent;
        if n % 2 == 1 {
            d["kind"] = json!("inform");
        }
        if n == 9 {
            assert_eq!(
                s.rpc("message.send", d)["error"]["data"]["name"],
                "hop_limit"
            );
            break;
        }
        parent = s.ok("message.send", d)["id"].clone();
        assert_eq!(
            db.query_row(
                "SELECT json_extract(body,'$.hops') FROM messages WHERE id=?",
                [parent.as_str().unwrap()],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            n
        );
    }
    assert_eq!(
        db.query_row(
            "SELECT COUNT(DISTINCT thread) FROM messages WHERE sender='sona'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

fn revoke_here(w: &World, dir: &str) -> std::process::Output {
    in_terminal(&["--home", &w.home(), "client", "revoke", "sona", "."])
        .envs(w.vars.iter().cloned())
        .current_dir(w.file(dir))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn revoke_dot_accepts_the_project_root_with_or_without_git() {
    for git in [true, false] {
        let w = World::new();
        if git {
            std::fs::create_dir(w.file("proj/.git")).unwrap();
        }
        w.status();
        let mut s = Link::new(&w);
        approve(&w, &mut s, &scope(&w));
        let result = revoke_here(&w, "proj");
        assert!(result.status.success(), "git={git}: {result:?}");
        assert!(w.status().get("clients").is_none());
    }
}

#[test]
fn revoke_rejects_an_empty_project_with_path_guidance() {
    let w = World::new();
    w.status();
    let result = terminal(&w, &["revoke", "sona", ""], b"");
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("give the project path from em status")
    );
}

#[test]
fn operator_sees_all_pages_and_can_revoke_from_a_repository_subfolder() {
    let w = World::new();
    std::fs::create_dir(w.file("proj/.git")).unwrap();
    std::fs::create_dir(w.file("proj/sub")).unwrap();
    w.status();
    let p = scope(&w);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    let db = rusqlite::Connection::open(w.file("h/em.db")).unwrap();
    db.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<70)
        INSERT INTO client_projects SELECT 'sona','/p/'||i FROM n;",
    )
    .unwrap();
    let page = s.ok("client.list", json!({}));
    assert_eq!(page["clients"].as_array().unwrap().len(), 64);
    assert!(page["next"].is_object());
    let rows = w.status()["clients"].as_array().unwrap().clone();
    assert_eq!(rows.len(), 71);
    assert!(
        rows.windows(2)
            .all(|r| r[0]["project"].as_str() < r[1]["project"].as_str())
    );
    let result = revoke_here(&w, "proj/sub");
    assert!(result.status.success(), "{result:?}");
    assert_eq!(w.status()["clients"].as_array().unwrap().len(), 70);
    assert_eq!(
        s.rpc("message.send", ask())["error"]["data"]["name"],
        "denied"
    );
}

// Preload an actual terminal before starting the command, so a scheduling
// race in the test cannot put the early answer after the prompt.
#[test]
fn an_answer_typed_before_the_approval_question_is_discarded() {
    use std::{
        fs::File,
        io::{BufRead, BufReader, Write},
        os::{fd::FromRawFd, unix::process::CommandExt},
        process::Command,
        ptr::null_mut,
    };
    let w = World::new();
    w.status();
    let mut s = Link::new(&w);
    let p = scope(&w);
    let pending = s.ok("client.open", p.clone());
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty writes two new descriptors on success. File owns each once.
    assert_eq!(
        unsafe { libc::openpty(&mut master, &mut slave, null_mut(), null_mut(), null_mut()) },
        0
    );
    let (mut master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    master.write_all(b"yes\n").unwrap();
    let mut cmd = Command::new(EM);
    cmd.args([
        "--home",
        &w.home(),
        "client",
        "allow",
        pending["request"].as_str().unwrap(),
    ])
    .stdin(slave.try_clone().unwrap())
    .stderr(slave);
    // SAFETY: only async-signal-safe operations between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    drop(cmd);
    let mut tty = BufReader::new(master);
    loop {
        let mut line = String::new();
        assert_ne!(tty.read_line(&mut line).unwrap(), 0);
        if line.trim_end().ends_with("Type yes to allow.") {
            break;
        }
    }
    tty.get_mut().write_all(b"no\n").unwrap();
    assert!(!child.wait().unwrap().success());
    assert_eq!(s.ok("client.open", p)["state"], "pending");
}

#[test]
fn revoke_uses_stored_scope_even_after_a_parent_becomes_a_repository() {
    let mut w = World::new();
    w.start("b", &[]);
    let child = scope(&w);
    let mut first = Link::new(&w);
    approve(&w, &mut first, &child);
    std::fs::create_dir(w.file(".git")).unwrap();
    // Even a single nested route makes the repository shorthand ambiguous.
    let result = revoke_here(&w, ".");
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("use the exact project path"));
    let parent = json!({"name":"sona","project":w.dir.canonicalize().unwrap()});
    let mut second = Link::new(&w);
    approve(&w, &mut second, &parent);
    assert!(!revoke_here(&w, "proj").status.success());
    assert!(!revoke_here(&w, ".").status.success());
    assert_eq!(w.status()["clients"].as_array().unwrap().len(), 2);
    let path = child["project"].as_str().unwrap();
    let args = ["revoke", "sona", path];
    let output = terminal(&w, &args, b"");
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                .contains(&format!("Revoked \"sona\" for {path:?}.")),
        "{output:?}"
    );
    assert!(!terminal(&w, &args, b"").status.success());
    refused(first.rpc("message.send", ask()));
    assert_eq!(second.ok("client.open", parent.clone())["state"], "open");
    assert_eq!(w.status()["clients"][0]["project"], parent["project"]);
}

#[test]
fn a_replaced_directory_cannot_retarget_repeated_revocation() {
    let w = World::new();
    w.status();
    let child = scope(&w);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &child);
    std::fs::rename(w.file("proj"), w.file("other")).unwrap();
    std::os::unix::fs::symlink(w.file("other"), w.file("proj")).unwrap();
    let other = scope(&w);
    let mut t = Link::new(&w);
    approve(&w, &mut t, &other);
    let path = child["project"].as_str().unwrap();
    assert!(
        !terminal(&w, &["revoke", "sona", path], b"")
            .status
            .success()
    );
    let exact = ["revoke", "--exact", "sona", path];
    operator(&w, &exact);
    assert!(!terminal(&w, &exact, b"").status.success());
    assert_eq!(w.status()["clients"][0]["project"], other["project"]);
}

#[test]
fn both_sender_modes_use_the_same_draft_and_cancel_rules() {
    let mut w = World::new();
    w.start("a", &[]);
    w.start("b", &[]);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &scope(&w));
    for name in ["a", "sona"] {
        let mut send = |draft: Value| -> Value {
            if name == "sona" {
                return s.rpc("message.send", draft);
            }
            let req = json!({"v":"em/0.3","id":1,"method":"message.send","params":draft});
            serde_json::from_str(&w.run(
                "a",
                &format!("echo '{req}' | {NC} {}/broker.sock", w.home()),
            ))
            .unwrap()
        };
        let mut d = json!({"from":"user","kind":"ask","to":["b"],"priority":1,"start_within_s":null,"attempt":null,"parts":[{"type":"text","text":"Ready?"}]});
        let first = send(d.clone());
        let id = first["result"]["id"].as_str().unwrap();
        assert!(em_protocol::id_ok(id, "msg_"));
        d["id"] = Value::Null;
        let duplicate = send(d.clone());
        assert_eq!(duplicate["result"]["id"], id);
        assert_eq!(duplicate["result"]["repeat"], true);
        let note = duplicate["result"]["note"].as_str().unwrap();
        assert_eq!(note.contains("in history"), name == "sona");
        assert_eq!(note.contains("will be given"), name == "a");
        d["id"] = json!("bad");
        assert_eq!(send(d)["error"]["data"]["name"], "invalid");
        let mut cancel = json!({"kind":"cancel","to":["wrong"],"reply_to":id,"parts":[{"type":"text","text":"Withdrawn"}]});
        assert_eq!(send(cancel.clone())["error"]["data"]["name"], "invalid");
        cancel["to"] = json!(["b"]);
        assert_eq!(send(cancel)["result"]["repeat"], false);
        let messages = s.ok("messages.list", json!({}));
        let original = messages["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .unwrap();
        assert_eq!(original["from"], name);
    }
}

#[test]
fn paired_sdk_rebinds_an_idle_connection_and_closes_the_grant() {
    use em_client::Pairing;
    let mut w = World::new();
    w.start("b", &[]);
    let p = scope(&w);
    let mut session = sdk(&w).pair("sona", p["project"].as_str().unwrap());
    let Pairing::Pending { request, .. } = session.open().unwrap() else {
        panic!("expected a new reference")
    };
    assert!(
        matches!(session.open().unwrap(),Pairing::Pending{request:ref key,..} if key==&request)
    );
    assert!(session.send(ask()).is_err());
    operator(&w, &["allow", &request]);
    assert_eq!(session.open().unwrap(), Pairing::Open);
    let sent = session.send(ask()).unwrap();
    assert_eq!(sent["repeat"], false);
    w.hook("b", "tool");
    w.tool("b", "answer", json!({"id":sent["id"],"text":"Ready."}));
    // IO_TIME uses the real socket clock, independent of EM_TEST_CLOCK.
    std::thread::sleep(std::time::Duration::from_secs(32));
    let again = session.send(ask()).unwrap();
    assert_eq!(again["repeat"], true);
    assert_eq!(again["state"], "answered");
    session.close().unwrap();
    assert!(session.send(ask()).is_err());
    assert_eq!(w.status()["clients"][0]["pid"], Value::Null);
}
