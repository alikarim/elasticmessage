//! A connection carries one outstanding request at a time. Transport errors
//! discard the stream: a late reply must not be mistaken for the next one.
use super::{BrokerRefusal, Client, RateLimited, frames, validate_reply};
use em_protocol::VERSION;
use serde_json::{Value, json};
use std::{
    io::{BufReader, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::Duration,
};

pub struct Connection {
    stream: Option<BufReader<UnixStream>>,
    next: u64,
}

impl Client {
    /// Keep the connection when a call establishes state on the socket.
    pub fn connect(&self) -> anyhow::Result<Connection> {
        let socket = UnixStream::connect(self.home.join("broker.sock"))?;
        Ok(Connection {
            stream: Some(BufReader::new(socket)),
            next: 1,
        })
    }

    /// Prepare a client for one name and project. Call PairedSession::open
    /// to request approval or bind an existing grant.
    pub fn pair(&self, name: &str, project: &str) -> PairedSession {
        PairedSession {
            client: self.clone(),
            scope: json!({"name":name,"project":project}),
            connection: None,
            approved: false,
        }
    }
}

impl Connection {
    /// Return the validated wire envelope, including structured refusals.
    pub fn request(
        &mut self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> anyhow::Result<Value> {
        let id = self.next;
        self.next = id
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("request ids exhausted"))?;
        let mut reader = self
            .stream
            .take()
            .ok_or_else(|| anyhow::anyhow!("connection closed"))?;
        let socket = reader.get_mut();
        socket.set_read_timeout(Some(limit))?;
        socket.set_write_timeout(Some(limit))?;
        let frame = json!({"v":VERSION,"id":id,"method":method,"params":params});
        socket.write_all(format!("{frame}\n").as_bytes())?;
        let line = frames(&mut reader, 16 * 1024 * 1024)
            .next()
            .ok_or_else(|| anyhow::anyhow!("broker disconnected before replying"))??;
        let reply: Value = serde_json::from_str(&line)?;
        validate_reply(&reply, id)?;
        self.stream = Some(reader);
        Ok(reply)
    }

    pub fn call_in(
        &mut self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> anyhow::Result<Value> {
        let mut a = self.request(method, params, limit)?;
        if let Some(m) = a["error"]["message"].as_str() {
            if a["error"]["code"] == em_protocol::number("rate_limited")
                && a["error"]["data"]["name"] == "rate_limited"
            {
                return Err(RateLimited(m.to_owned()).into());
            }
            if let Some(code) = a["error"]["code"].as_i64() {
                return Err(BrokerRefusal {
                    code,
                    message: m.to_owned(),
                }
                .into());
            }
            anyhow::bail!("{m}");
        }
        Ok(a["result"].take())
    }

    pub fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        self.call_in(method, params, Duration::from_secs(5))
    }

    /// Wait for the server to release this socket before starting a new
    /// pairing. This releases no approved grant.
    pub fn disconnect(self) -> anyhow::Result<()> {
        use std::io::Read;
        if let Some(mut stream) = self.stream {
            stream
                .get_ref()
                .set_read_timeout(Some(Duration::from_secs(5)))?;
            stream.get_ref().shutdown(std::net::Shutdown::Write)?;
            anyhow::ensure!(stream.read(&mut [0])? == 0, "unexpected data on disconnect");
        }
        Ok(())
    }

    /// Between calls there can be no unsolicited frames. Readability means
    /// EOF or unexpected bytes. Check before writing, without consuming data.
    fn disconnected(&self) -> bool {
        let Some(stream) = &self.stream else {
            return true;
        };
        let mut fd = libc::pollfd {
            fd: stream.get_ref().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: fd lives for this call and describes one open socket.
        unsafe { libc::poll(&mut fd, 1, 0) > 0 }
    }
}

/// One approved local sender. Dropping this handle disconnects the socket.
/// Call close to give up the process grant on every connection in this scope.
pub struct PairedSession {
    client: Client,
    scope: Value,
    connection: Option<Connection>,
    approved: bool,
}

#[derive(Debug, PartialEq)]
pub enum Pairing {
    Pending { request: String, expires_in_s: u64 },
    Open,
}

impl PairedSession {
    /// Repeat on the same handle while pending, every 15 seconds. A change
    /// of reference requires fresh confirmation by the operator.
    pub fn open(&mut self) -> anyhow::Result<Pairing> {
        self.approved = false;
        if self
            .connection
            .as_ref()
            .is_none_or(Connection::disconnected)
        {
            self.connection = Some(self.client.connect()?);
        }
        let reply = self
            .connection
            .as_mut()
            .unwrap()
            .call("client.open", self.scope.clone())?;
        match reply["state"].as_str() {
            Some("open")
                if reply["name"] == self.scope["name"]
                    && reply["project"] == self.scope["project"] =>
            {
                self.approved = true;
                Ok(Pairing::Open)
            }
            Some("pending") => Ok(Pairing::Pending {
                request: reply["request"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("missing pairing reference"))?
                    .to_owned(),
                expires_in_s: reply["expires_in_s"]
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("missing pairing deadline"))?,
            }),
            _ => anyhow::bail!("unexpected client.open response"),
        }
    }

    fn ready(&mut self) -> anyhow::Result<&mut Connection> {
        anyhow::ensure!(
            self.approved,
            "call open and obtain approval before sending"
        );
        if self
            .connection
            .as_ref()
            .is_none_or(Connection::disconnected)
        {
            anyhow::ensure!(
                self.open()? == Pairing::Open,
                "grant ended; call open for a new pairing"
            );
        }
        Ok(self.connection.as_mut().unwrap())
    }

    /// Rebind a closed idle socket before sending. Never replay a send after
    /// an I/O failure. Supply a stable message ID to reconcile an uncertain result.
    pub fn send(&mut self, draft: Value) -> anyhow::Result<Value> {
        self.ready()?.call("message.send", draft)
    }

    pub fn close(&mut self) -> anyhow::Result<()> {
        self.ready()?.call("client.close", json!({}))?;
        self.approved = false;
        self.connection = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    #[test]
    fn a_stale_id_invalidates_the_stream_and_does_not_replay_the_send() {
        let (socket, other) = UnixStream::pair().unwrap();
        let mut conn = Connection {
            stream: Some(BufReader::new(socket)),
            next: 1,
        };
        let peer = std::thread::spawn(move || {
            let mut reader = BufReader::new(other);
            for expected in 1..=2 {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(&line).unwrap()["id"],
                    expected
                );
                writeln!(reader.get_mut(), "{}", json!({"id":1,"result":null})).unwrap();
            }
            assert_eq!(reader.read_line(&mut String::new()).unwrap(), 0);
        });
        conn.call("client.list", json!({})).unwrap();
        assert!(
            conn.call("message.send", json!({}))
                .unwrap_err()
                .to_string()
                .contains("mismatched")
        );
        assert!(conn.call("client.list", json!({})).is_err());
        peer.join().unwrap();
    }
}
