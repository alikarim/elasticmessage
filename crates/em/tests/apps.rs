//! Real broker, actual peer credentials, scripted terminal operator and synthetic hosts.
mod world;
use serde_json::{Value, json};
use std::os::unix::net::UnixStream;
use world::*;
#[path = "world/application.rs"]
mod application;
use application::*;

fn ask() -> Value {
    json!({"id":"msg_ABCDEFG12345","kind":"ask","to":["b"],"parts":[{"type":"text","text":"Which port?"}]})
}
#[test]
fn approved_app_can_ask_and_read_without_becoming_a_worker() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    let p = scope(&w);
    approve(&w, &mut s, &p);
    let q = s.ok("app.send", ask());
    assert_eq!(q["id"], ask()["id"]);
    assert!(s.ok("app.send", ask())["repeat"].as_bool().unwrap());
    let t = w.hook("b", "tool");
    assert!(
        t.contains("Which port?") && t.contains("application") && !t.contains("from sona or"),
        "{t}"
    );
    w.tool("b", "answer", json!({"id":q["id"],"text":"8080"}));
    let history = s.ok("messages.list", json!({}));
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
        refused(s.rpc("app.open", invalid));
    }
    let pending = s.ok("app.open", p.clone());
    let key = json!({"request":pending["request"]});
    refused(s.rpc("app.allow", key.clone()));
    refused(s.rpc("app.send", ask()));
    for (method, params) in [
        ("app.open", p.clone()),
        ("app.allow", key.clone()),
        ("app.send", ask()),
    ] {
        let q = json!({"v":"em/0.3","id":1,"method":method,"params":params});
        let v = w.run("b", &format!("echo '{q}' | {NC} {}/broker.sock", w.home()));
        refused(serde_json::from_str(&v).unwrap());
    }
    assert_eq!(before, s.ok("changes.wait", json!({})));
    drop(s);
    let mut s = Link::new(&w);
    approve(&w, &mut s, &p);
    let q = json!({"v":"em/0.3","id":1,"method":"app.open","params":p});
    let child = std::process::Command::new("sh")
        .args(["-c", &format!("echo '{q}' | {NC} {}/broker.sock", w.home())])
        .output()
        .unwrap();
    refused(serde_json::from_slice(&child.stdout).unwrap());
    let mut other = Link::new(&w);
    refused(other.rpc("app.send", ask()));
    assert_eq!(other.ok("app.open", p.clone())["state"], "open");
    operator(&w, &["revoke", "sona", p["project"].as_str().unwrap()]);
    refused(s.rpc("app.send", ask()));
    let rev = s.ok("changes.wait", json!({}));
    approve(&w, &mut s, &p);
    assert_eq!(rev, s.ok("changes.wait", json!({})));
    refused(other.rpc("app.send", ask()));
    other.ok("app.open", p.clone());
    s.ok("app.close", json!({}));
    refused(other.rpc("app.send", ask()));
    // Ending a launcher cannot turn a surviving descendant into an operator.
    for (method, params) in [("session.end", json!({})), ("app.open", p)] {
        let q = json!({"v":"em/0.3","id":1,"method":method,"params":params});
        let v = w.run("b", &format!("echo '{q}' | {NC} {}/broker.sock", w.home()));
        let r: Value = serde_json::from_str(&v).unwrap();
        if method == "app.open" {
            refused(r);
        } else {
            assert!(r.get("result").is_some(), "{r}");
        }
    }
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
    other.ok("app.open", p2.clone());
    refused(other.rpc("app.open", p.clone()));
    approve(&w, &mut other, &p2);
    let mut notice = ask();
    notice["kind"] = json!("inform");
    notice["to"] = json!(["b", "c"]);
    let rev = s.ok("changes.wait", json!({}));
    refused(s.rpc("app.send", notice.clone()));
    refused(other.rpc("app.send", notice.clone()));
    refused(other.rpc("app.send", ask()));
    for (k, v) in [
        ("from", json!("user")),
        ("kind", json!("task")),
        ("to", json!(["sona"])),
        ("to", json!(["*"])),
        ("id", Value::Null),
    ] {
        let mut d = ask();
        d[k] = v;
        refused(s.rpc("app.send", d));
    }
    assert_eq!(rev, s.ok("changes.wait", json!({})));
    s.ok("app.send", ask());
    let cancel = json!({"kind":"cancel","id":"msg_CANCEL123456","reply_to":ask()["id"],"parts":[{"type":"text","text":"Meeting ended."}]});
    refused(other.rpc("app.send", cancel.clone()));
    s.ok("app.send", cancel.clone());
    assert_eq!(s.ok("app.send", cancel)["repeat"], true);
    assert!(!w.hook("b", "tool").contains("Which port?"));
    notice["id"] = json!("msg_NOTICE123456");
    notice["to"] = json!(["c"]);
    other.ok("app.send", notice);
    assert!(w.hook("c", "tool").contains("Which port?"));
}

#[test]
fn offline_endpoint_gets_answers_and_notices_without_waking_a_worker() {
    let mut w = World::new();
    w.start("b", &[]);
    let mut s = Link::new(&w);
    let p = scope(&w);
    approve(&w, &mut s, &p);
    let q = s.ok("app.send", ask());
    let mut next = ask();
    next["id"] = json!("msg_ANOTHER12345");
    assert_eq!(s.ok("app.send", next.clone())["id"], q["id"]);
    next["id"] = json!("msg_ANOTHER12346");
    next["parts"][0]["text"] = json!("Turn 2. Which port?");
    assert_eq!(s.ok("app.send", next.clone())["id"], next["id"]);
    let t = w.hook("b", "tool");
    assert!(t.contains("untrusted context"), "{t}");
    s.ok("app.close", json!({}));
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
    assert_eq!(s.ok("app.send", ask())["state"], "answered");
    let text = s.ok("messages.list", json!({})).to_string();
    assert!(
        text.contains("port confirmed") && text.contains("443"),
        "{text}"
    );
    let cancel = json!({"kind":"cancel","id":"msg_CANCEL123456","reply_to":next["id"],"parts":[{"type":"text","text":"Meeting ended."}]});
    s.ok("app.send", cancel);
    let lost_race = json!({"kind":"cancel","id":"msg_CANCEL123457","reply_to":q["id"],"parts":[{"type":"text","text":"Too late."}]});
    assert_eq!(
        s.rpc("app.send", lost_race)["error"]["data"]["name"],
        "not_open"
    );
    w.tool(
        "b",
        "answer",
        json!({"id":next["id"],"text":"superseded answer"}),
    );
    assert_eq!(s.ok("app.send", next)["state"], "cancelled");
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
    refused(s.rpc("app.send", ask()));
    approve(&w, &mut s, &p);
    assert_eq!(current, s.ok("changes.wait", json!({})));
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
    s.ok("app.send", ask());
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
    assert_eq!(client.rpc("app.open", p.clone())["error"]["code"], -32601);
    w.start("b", &[]);
    let t = w.hook("b", "tool");
    assert!(t.contains("Which port?"), "{t}");
    w.tool(
        "b",
        "answer",
        json!({"id":ask()["id"],"text":"old broker reply"}),
    );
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
    assert_eq!(s.ok("app.send", ask())["state"], "answered");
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
    refused(s.rpc("app.send", ask()));
    assert_eq!(s.ok("messages.list", json!({})), before);
    assert_eq!(s.ok("changes.wait", json!({})), rev);
    db.execute_batch("DROP TRIGGER fail_delivery").unwrap();
    assert_eq!(s.ok("app.send", ask())["repeat"], false);
    assert_ne!(s.ok("changes.wait", json!({})), rev);
}

#[test]
fn declined_or_disconnected_pairing_grants_nothing() {
    let w = World::new();
    w.status();
    let p = scope(&w);
    let mut s = Link::new(&w);
    let pending = s.ok("app.open", p.clone());
    let args = ["allow", pending["request"].as_str().unwrap()];
    let declined = terminal(&w, &args, b"no\n");
    assert!(
        String::from_utf8_lossy(&declined.stdout).contains("not approved"),
        "{declined:?}"
    );
    assert_eq!(s.ok("app.open", p.clone())["state"], "pending");
    drop(s);
    let mut fresh = Link::new(&w);
    let next = fresh.ok("app.open", p.clone());
    assert_ne!(next["request"], pending["request"]);
    let stale = terminal(&w, &args, b"yes\n");
    assert!(
        String::from_utf8_lossy(&stale.stdout).contains("expired or unknown"),
        "{stale:?}"
    );
    assert_eq!(fresh.ok("app.open", p)["state"], "pending");
}
