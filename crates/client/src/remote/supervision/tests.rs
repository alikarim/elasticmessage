use super::*;
use std::{path::Path, process::Command};

const SESSION: &str = "ses_1234567890";
const TASK: &str = "msg_1234567890";
fn profile() -> Profile {
    Profile {
        origin: "https://localhost:9443".into(),
        room: "lab".into(),
        incarnation: "inc_1234567890".into(),
        mode: Mode::Agent {
            name: "worker".into(),
            host_slot: "desk".into(),
        },
        allow_remote: false,
        pin: None,
        ca: vec![1],
    }
}
fn credential() -> Credential {
    Credential::read("test-only".as_bytes(), false).unwrap()
}
fn open(path: &Path) -> Store {
    crate::private_dir(path).unwrap();
    Store::open(&Profiles::open(path).unwrap(), &profile(), &credential()).unwrap()
}
fn path() -> std::path::PathBuf {
    std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(new_id("supervisor-"))
}
fn launched(db: &Store) -> String {
    let p = payload("worker", vec![]).unwrap();
    let id = p["operation_id"].as_str().unwrap();
    db.prepare_open((42, i64::MAX), &p, 0).unwrap();
    db.transition(id, "Prepared", "MayHaveSent").unwrap();
    db.opened(
        id,
        &json!({"session_id":SESSION,"lease_id":4,"lease_epoch":2,"expires_at_broker_ms":300000}),
    )
    .unwrap();
    id.into()
}

#[test]
fn c16_explicit_sender_list() {
    assert_eq!(payload("worker", vec![]).unwrap()["tasks_from"], json!([]));
    assert_eq!(
        payload("worker", vec!["z".into(), "a".into()]).unwrap()["tasks_from"],
        json!(["a", "z"])
    );
    for bad in [
        vec!["a".into(), "a".into()],
        vec!["".into()],
        (0..257).map(|n| format!("p{n}")).collect(),
    ] {
        assert!(payload("worker", bad).is_err())
    }
}
#[test]
fn c14_replacement_preserves_fence_and_epoch_floor() {
    let dir = path();
    let db = open(&dir);
    let id = launched(&db);
    assert_eq!(db.pending().unwrap()[0]["phase"], "Live");
    assert_eq!(db.launch().unwrap().unwrap().start, i64::MAX);
    let profiles = Profiles::open(&dir).unwrap();
    assert!(matches!(
        Store::open(&profiles, &profile(), &credential()),
        Err(Error::Busy)
    ));
    db.transition(&id, "Live", "Stale").unwrap();
    let next = payload("worker", vec![]).unwrap();
    db.prepare_open((100, 122), &next, 2).unwrap();
    let l = db.launch().unwrap().unwrap();
    assert_eq!(l.fence.unwrap()["session_id"], SESSION);
    db.transition(&l.id, "Prepared", "MayHaveSent").unwrap();
    assert!(db.opened(&l.id,&json!({"session_id":"ses_0123456789","lease_id":10,"lease_epoch":2,"expires_at_broker_ms":444444})).is_err());
    assert_eq!(db.launch().unwrap().unwrap().phase, "MayHaveSent");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn c21_c22_storage_and_evidence() {
    let dir = path();
    let db = open(&dir);
    launched(&db);
    let a = db.reserve(SESSION, TASK, 1).unwrap();
    db.execute_batch("PRAGMA query_only=ON").unwrap();
    assert_eq!(db.begin(SESSION, &a), Err(Error::Storage));
    db.execute_batch("PRAGMA query_only=OFF").unwrap();
    assert_eq!(db.begin("ses_OTHER00000", &a), Err(Error::Denied));
    db.begin(SESSION, &a).unwrap();
    assert!(db.begin(SESSION, &a).is_err());
    assert!(db.reserve("ses_OTHER00000", TASK, 1).is_err());
    for t in [" ", "a\0b", &"x".repeat(4001)] {
        assert!(db.note(&a, t).is_err())
    }
    let t = "😀".repeat(4000);
    let first = db.note(&a, &t).unwrap();
    assert_ne!(first.0, a);
    assert_eq!(first.1["operation_id"], a);
    assert!(db.note(&a, "different").is_err());
    drop(db);
    let db = open(&dir);
    assert_eq!(db.note(&a, &t).unwrap(), first);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn c21_checked_replay_keeps_exact_key_and_attempt() {
    let dir = path();
    let db = open(&dir);
    let make = || json!({"session_id":SESSION,"id":TASK,"attempt":1,"found":"unclear","note":"no evidence"});
    let send =
        |s: &Store, p: &mut Value| s.prepare_call(SESSION, "request.checked", p, "key", "fnd_");
    let mut q = make();
    let (key, was_sent) = send(&db, &mut q).unwrap();
    assert!(!was_sent);
    drop(db);
    let db = open(&dir);
    for (field, v) in [("attempt", json!(2)), ("note", json!("new"))] {
        let mut p = make();
        p[field] = v;
        assert_eq!(send(&db, &mut p), Err(Error::Pending))
    }
    let mut p = make();
    assert_eq!(send(&db, &mut p).unwrap(), (key, true));
    assert_eq!(p, q);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn c14_c21_crash_exits() {
    if let Some(path) = std::env::var_os("EM_LAUNCH_TEST") {
        let db = open(Path::new(&path));
        let launch = launched(&db);
        let (id, _) = db
            .prepare_call(
                SESSION,
                "message.send",
                &mut json!({"kind":"accept"}),
                "id",
                "msg_",
            )
            .unwrap();
        db.record(&id, "ok").unwrap();
        let action = db.reserve(SESSION, TASK, 1).unwrap();
        db.begin(SESSION, &action).unwrap();
        std::fs::write(Path::new(&path).join("effect"), b"x").unwrap();
        cut("effect.after");
        db.transition(&launch, "Live", "Stopping").unwrap();
        db.note(&action, "late").unwrap();
        panic!("unreached cut")
    }
    for at in [
        "open.prepared",
        "open.transmit",
        "open.reply",
        "open.recorded",
        "agent.prepared",
        "agent.transmit",
        "agent.recorded",
        "start.before",
        "start.after",
        "effect.after",
        "stop.transmit",
        "note.prepared",
        "note.transmit",
    ] {
        let dir = path();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "remote::supervision::tests::c14_c21_crash_exits"])
            .env("EM_CLIENT_TEST_CUT", at)
            .env("EM_LAUNCH_TEST", &dir)
            .output()
            .unwrap();
        assert_eq!(
            child.status.code(),
            Some(86),
            "{at}: {}",
            String::from_utf8_lossy(&child.stderr)
        );
        let db = open(&dir);
        let row = db.launch().unwrap().unwrap();
        assert_eq!(
            row.phase,
            match at {
                "open.prepared" => "Prepared",
                "open.transmit" | "open.reply" => "MayHaveSent",
                "stop.transmit" | "note.prepared" | "note.transmit" => "Stopping",
                _ => "Live",
            }
        );
        if at.starts_with("agent.") {
            let phase: String = db
                .query_row("SELECT phase FROM mutations", [], |r| r.get(0))
                .unwrap();
            assert_eq!(
                phase,
                match at {
                    "agent.prepared" => "Prepared",
                    "agent.transmit" => "MayHaveSent",
                    _ => "Recorded",
                }
            )
        }
        if let Some(id) = db
            .pending()
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .find_map(|r| r["action"].as_str())
        {
            assert!(db.reserve(SESSION, TASK, 1).is_err());
            if at != "start.before" {
                assert!(db.begin(SESSION, id).is_err())
            }
            if at.starts_with("note.") {
                let key: String = db
                    .query_row("SELECT id FROM notes", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(db.note(id, "late").unwrap().0, key)
            }
        }
        assert_eq!(
            dir.join("effect").exists(),
            matches!(
                at,
                "effect.after" | "stop.transmit" | "note.prepared" | "note.transmit"
            )
        );
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
