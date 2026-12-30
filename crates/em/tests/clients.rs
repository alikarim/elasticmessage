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
        ("from", json!("user")),
        ("kind", json!("task")),
        ("to", json!(["sona"])),
        ("to", json!(["*"])),
        ("id", Value::Null),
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
fn offline_endpoint_gets_answers_and_notices_without_waking_a_worker() {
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
    let result = in_terminal(&["--home", &w.home(), "client", "revoke", "sona", "."])
        .current_dir(w.file("proj/sub"))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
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
