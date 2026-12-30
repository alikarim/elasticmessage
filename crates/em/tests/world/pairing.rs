use crate::world::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    process::Stdio,
    time::Duration,
};

pub(super) struct Link(BufReader<UnixStream>);
impl Link {
    pub(super) fn new(w: &World) -> Self {
        let s = UnixStream::connect(w.file("h/broker.sock")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        Self(BufReader::new(s))
    }
    // Wait for the server to release the connection before competing for
    // the same pairing. A local drop alone does not acknowledge peer EOF.
    pub(super) fn disconnect(mut self) {
        self.0
            .get_ref()
            .shutdown(std::net::Shutdown::Write)
            .unwrap();
        assert_eq!(self.0.read_line(&mut String::new()).unwrap(), 0);
    }
    pub(super) fn rpc(&mut self, method: &str, params: Value) -> Value {
        let q = json!({"v":"em/0.3","id":1,"method":method,"params":params});
        writeln!(self.0.get_mut(), "{q}").unwrap();
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    pub(super) fn ok(&mut self, method: &str, params: Value) -> Value {
        let v = self.rpc(method, params);
        assert!(v.get("result").is_some(), "{method}: {v}");
        v["result"].clone()
    }
}
pub(super) fn scope(w: &World) -> Value {
    json!({"name":"sona","project":w.file("proj").canonicalize().unwrap()})
}
pub(super) fn terminal(w: &World, args: &[&str], answer: &[u8]) -> std::process::Output {
    let mut child = in_terminal(&[&["--home", &w.home(), "client"], args].concat())
        .envs(w.vars.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    // script combines the child's terminal output streams. A stale
    // request exits before the prompt, in which case there is no answer.
    let mut prefix = Vec::new();
    if args[0] == "allow" {
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        loop {
            let start = prefix.len();
            if stdout.read_until(b'\n', &mut prefix).unwrap() == 0 {
                break;
            }
            if String::from_utf8_lossy(&prefix[start..])
                .trim_end()
                .ends_with("Type yes to allow.")
            {
                input.write_all(answer).unwrap();
                break;
            }
        }
        prefix.extend_from_slice(stdout.buffer());
        child.stdout = Some(stdout.into_inner());
    }
    let mut output = child.wait_with_output().unwrap();
    prefix.append(&mut output.stdout);
    output.stdout = prefix;
    output
}
pub(super) fn operator(w: &World, args: &[&str]) {
    let o = terminal(w, args, b"yes\n");
    assert!(o.status.success(), "{o:?}");
}
pub(super) fn approve(w: &World, s: &mut Link, p: &Value) {
    let pending = s.ok("client.open", p.clone());
    assert_eq!(pending["state"], "pending");
    assert_eq!(
        s.ok("client.open", p.clone())["request"],
        pending["request"]
    );
    operator(w, &["allow", pending["request"].as_str().unwrap()]);
    // Approval alone does not turn an operator socket into a sender.
    let draft = json!({"kind":"inform","id":"msg_UNOPENED1234","to":["b"],"parts":[{"type":"text","text":"Hello"}]});
    assert_eq!(
        s.rpc("message.send", draft)["error"]["data"]["name"],
        "denied"
    );
    assert_eq!(
        s.ok("client.open", p.clone()),
        json!({"state":"open","name":p["name"],"project":p["project"]})
    );
}
