//! Exercise the client binary against a real disposable managed room.
use em_client::remote::{Credential as Bearer, Profiles, Remote};
use em_remote::{
    Change, Credential, HostScopes, Limits, LocalRoomStore, OpenMode, Principal, Revocation, Role,
    RoomPolicy, RoomStore, StorePolicy, Transition,
    rustls::{
        crypto::aws_lc_rs,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
    serve_store,
};
use std::{fs, os::unix::fs::DirBuilderExt, process::Command, sync::Arc, time::Duration};
fn token(t: &str) -> Credential {
    Credential::bearer(t).unwrap()
}
#[tokio::test]
async fn managed_room_cli_recovery_and_restore() {
    fixture(false).await
}

#[tokio::test]
async fn managed_room_supervision() {
    fixture(true).await
}

// Run the managed server on an isolated em-clock. The client processes
// inherit real clocks, so the response from the server is the only oracle.
#[cfg(feature = "test-clock")]
#[tokio::test]
async fn lease_deadlines_and_reconnect() {
    if std::env::var_os("EM_RECONNECT_TEST").is_some() {
        fixture(true).await;
        return;
    }
    let path = std::env::temp_dir().join(em_protocol::new_id("lease-clock-"));
    fs::write(&path, "1700000000000 10000 10000 1\n").unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lease_deadlines_and_reconnect", "--nocapture"])
        .env("EM_TEST_CLOCK", &path)
        .env("EM_RECONNECT_TEST", "1")
        .status()
        .unwrap();
    fs::remove_file(path).unwrap();
    assert!(status.success())
}

async fn fixture(supervision: bool) {
    let dir = std::env::temp_dir().join(em_protocol::new_id("remote-client-"));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/remote_client/fixture.py");
    assert!(
        Command::new("python3")
            .arg(&script)
            .arg("cert")
            .current_dir(&dir)
            .status()
            .unwrap()
            .success()
    );
    let mut p = RoomPolicy {
        owner: "owner".into(),
        ..Default::default()
    };
    p.administrators.insert(token("manage"), "owner".into());
    p.members.roles.insert("owner".into(), Role::Owner);
    p.members
        .roles
        .insert("reader-account".into(), Role::Member);
    p.members.roles.insert("viewer".into(), Role::Observer);
    p.members
        .history_owners
        .insert("reader".into(), "reader-account".into());
    for (id, name, history, read, send) in [
        ("setup", "reader-account", None, true, true),
        ("launch-private-fixture", "reader-account", None, true, true),
        ("evict-fixture", "owner", None, true, true),
        ("sender-fixture", "owner", None, true, true),
        ("read-test", "viewer", None, true, false),
        ("test-history", "reader-account", Some("reader"), true, true),
        (
            "test-limited",
            "reader-account",
            Some("reader"),
            false,
            true,
        ),
    ] {
        p.tokens.insert(
            token(id),
            Principal {
                account: name.into(),
                history: history.map(str::to_owned),
                read,
                send,
                host: matches!(
                    id,
                    "setup" | "launch-private-fixture" | "evict-fixture" | "sender-fixture"
                )
                .then(|| format!("fixture-host-{}", p.tokens.len())),
                expires: Duration::MAX,
            },
        );
    }
    p.scopes.insert(
        token("setup"),
        HostScopes {
            supervise: true,
            admin: false,
        },
    );
    for (id, admin) in [
        ("launch-private-fixture", false),
        ("evict-fixture", true),
        ("sender-fixture", false),
    ] {
        p.scopes.insert(
            token(id),
            HostScopes {
                supervise: !admin,
                admin,
            },
        );
    }
    let policy = || StorePolicy {
        metrics: token("metrics"),
        provisioners: [(token("create"), "owner".into())].into(),
        rooms: [("room_A".into(), p.clone())].into(),
    };
    let store = LocalRoomStore::open_with_recovery(
        &dir.join("room"),
        OpenMode::CreateNew,
        policy(),
        Limits::default(),
        token("recovery"),
    )
    .unwrap();
    let receipt = store
        .change(
            token("create"),
            "room_A".into(),
            Change {
                operation_id: em_protocol::new_id("op_"),
                expected_version: 0,
                action: Transition::Create,
                inventory: None,
            },
        )
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let cert = CertificateDer::from_pem_file(dir.join("server.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    let listener = listener.into_std().unwrap();
    let serve = |store: &LocalRoomStore| {
        tokio::spawn(serve_store(
            tokio::net::TcpListener::from_std(listener.try_clone().unwrap()).unwrap(),
            store.clone(),
            Arc::new(aws_lc_rs::default_provider()),
            vec![cert.clone()],
            key.clone_key(),
        ))
    };
    let server = serve(&store);
    let mut cmd = Command::new("python3");
    cmd.arg("-B")
        .arg(script)
        .arg(env!("CARGO_BIN_EXE_em"))
        .arg(port.to_string())
        .arg(&receipt.incarnation)
        .current_dir(&dir);
    if supervision {
        cmd.env("RUN_SUPERVISION", "1");
    }
    let result = tokio::task::spawn_blocking(move || cmd.status())
        .await
        .unwrap()
        .unwrap();
    assert!(result.success());
    if supervision {
        server.abort();
        let _ = server.await;
        drop(store);
        fs::remove_dir_all(dir).unwrap();
        return;
    }
    let profiles = Profiles::open(&dir).unwrap();
    let connect = async |alias: &str, key: &str| {
        let credential = Bearer::read(key.as_bytes(), false).unwrap();
        let p = profiles.load(alias, &credential).unwrap();
        Remote::connect(p, credential).await
    };
    let room = || "room_A".to_string();
    let op = || em_protocol::new_id("op_");
    // Stop the service after authentication, then cut the transport on the
    // next send. Keep the bound port so a restart has the same trust binding.
    let client = connect("reader", "test-history").await.unwrap();
    let mut writer = client.history(&profiles).await.unwrap();
    server.abort();
    let _ = server.await;
    drop(store);
    let lock = fs::File::open(dir.join("room")).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Err(e) = lock.try_lock() {
            assert!(matches!(e, std::fs::TryLockError::WouldBlock));
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    drop(lock);
    let cut = tokio::net::TcpListener::from_std(listener.try_clone().unwrap()).unwrap();
    let reject = async { drop(cut.accept().await.unwrap()) };
    let (failed, ()) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(writer.send("inform", "worker", "across restart"), reject)
    })
    .await
    .unwrap();
    assert!(failed.is_err());
    drop(writer);
    drop(client);
    let key = Bearer::read(b"test-history".as_slice(), false).unwrap();
    let pending = profiles.pending("reader", &key).await.unwrap();
    assert_eq!(pending[0]["phase"], "MayHaveSent");
    let id = pending[0]["id"].as_str().unwrap();
    let store = LocalRoomStore::open_with_recovery(
        &dir.join("room"),
        OpenMode::Resume,
        policy(),
        Limits::default(),
        token("recovery"),
    )
    .unwrap();
    let server = serve(&store);
    let fresh = connect("reader", "test-history").await.unwrap();
    let mut writer = fresh.history(&profiles).await.unwrap();
    let recovered = writer.recover(id).await.unwrap();
    assert_eq!(recovered["id"], id);
    assert_eq!(writer.recover(id).await.unwrap(), recovered);
    drop(writer);
    let observer = connect("view", "read-test").await.unwrap();
    let socket = observer.socket().await.unwrap();
    let before = socket.snapshot(None).await.unwrap();
    assert_eq!(before.messages_seen, 6);
    assert_eq!(before.recent.back().unwrap()["id"], id);
    let revocation = store.revoke(
        token("manage"),
        room(),
        op(),
        receipt.version,
        Revocation::Token(token("read-test")),
    );
    let (revoked, waited) = tokio::join!(revocation, socket.wait(&before.cursor));
    let version = revoked.unwrap().version;
    assert!(waited.is_err());
    assert!(observer.snapshot(None).await.is_err());
    assert!(connect("view", "read-test").await.is_err());

    // A real restore rotates the incarnation while the history reader waits.
    let cut = store
        .backup(token("recovery"), room(), op(), version)
        .await
        .unwrap()
        .inventory
        .unwrap();
    let history = connect("reader", "test-history").await.unwrap();
    let socket = history.socket().await.unwrap();
    let before = socket.snapshot(None).await.unwrap();
    let restore = store.restore(token("recovery"), room(), op(), version, cut);
    let (restored, waited) = tokio::join!(restore, socket.wait(&before.cursor));
    let new = restored.unwrap();
    assert_ne!(new.incarnation, receipt.incarnation);
    assert!(waited.is_err());
    assert!(history.snapshot(None).await.is_err());
    assert!(connect("reader", "test-history").await.is_err());
    assert_eq!(history.profile().incarnation, receipt.incarnation);
    server.abort();
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}
