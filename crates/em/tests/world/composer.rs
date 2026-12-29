use super::*;
use std::{
    fs,
    net::{TcpListener, TcpStream},
};

fn submit(socket: &mut BufReader<TcpStream>, draft: Value) -> Value {
    writeln!(socket.get_mut(), "{draft}").unwrap();
    let mut line = String::new();
    socket.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn six_launchers_exchange_thirty_questions() {
    let mut w = World::new();
    let exe = w.file("bin/em");
    fs::copy(EM, &exe).unwrap();
    fs::copy(w.file("bin/claude"), w.file("bin/node")).unwrap();
    let config = w.file("config.json");
    fs::write(&config, "{}").unwrap();
    fs::write(w.file("bin/model-agent.mjs"), "").unwrap();
    let hosts = ["claude", "codex", "pi", "agy", "model", "server"];
    let mut connections = Vec::new();
    for host in hosts {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let key = "a".repeat(64);
        let proof = "b".repeat(64);
        let link = format!("{}:{key}:{proof}", listener.local_addr().unwrap().port());
        w.vars = vec![("EM_COMPOSER", link.into())];
        let mut args = vec![];
        if host == "model" {
            args.extend(["--tasks-from", "claude"]);
        }
        if matches!(host, "model" | "server") {
            args.extend(["--", "--config", config.to_str().unwrap()]);
        }
        w.launch_with(exe.to_str().unwrap(), host, host, &args);
        listener.set_nonblocking(true).unwrap();
        let mut accepted = None;
        assert!(until(5, || {
            accepted = listener.accept().ok();
            accepted.is_some()
        }));
        let mut socket = BufReader::new(accepted.unwrap().0);
        socket.get_ref().set_nonblocking(false).unwrap();
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let mut line = String::new();
        socket.read_line(&mut line).unwrap();
        let hello: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(hello, json!({"key":key,"name":host,"pid":w.launcher(host)}));
        writeln!(socket.get_mut(), "{proof}").unwrap();
        assert_eq!(w.run(host, "printenv EM_COMPOSER || true"), "");
        connections.push(socket);
    }
    w.vars.clear();
    for (from, socket) in hosts.into_iter().zip(&mut connections) {
        for to in hosts {
            if to == from {
                continue;
            }
            let text = format!("Question from {from} to {to}");
            let reply = submit(
                socket,
                json!({"kind":"ask","to":to,"text":text,"from":"somebody-else"}),
            );
            let id = reply["id"]
                .as_str()
                .unwrap_or_else(|| panic!("{from} to {to}: {reply}"));
            let requests = w.status();
            let r = requests["requests"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .unwrap();
            assert_eq!(r["from"], from);
            assert_eq!(r["to"], to);
            assert_eq!(r["parts"][0]["text"], text);
            w.tool(to, "inbox", json!({}));
            let answer = w.tool(
                to,
                "answer",
                json!({"id":id,"outcome":"reply","text":"Received."}),
            );
            assert!(
                w.status()["requests"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["id"] == id && r["state"] == "answered"),
                "{from} to {to}: {answer}"
            );
        }
    }
    assert_eq!(w.status()["requests"].as_array().unwrap().len(), 30);
    for kind in ["answer", "session.end", "task"] {
        let r = submit(
            &mut connections[1],
            json!({"kind":kind,"to":"model","text":"Unapproved"}),
        );
        assert!(r["error"].is_string(), "{r}");
    }
    for kind in ["tell", "task"] {
        let r = submit(
            &mut connections[0],
            json!({"kind":kind,"to":"model","text":"Approved"}),
        );
        assert!(r["id"].is_string(), "{r}");
    }
}
