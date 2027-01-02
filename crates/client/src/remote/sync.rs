use super::*;
use serde::Serialize;
use std::collections::VecDeque;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Cursor {
    pub epoch: String,
    pub rev: u64,
}
impl Cursor {
    pub(super) fn parse(v: &Value) -> Result<Self> {
        let epoch = v["epoch"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 64)
            .ok_or(Error::Protocol)?
            .into();
        let rev = v["rev"]
            .as_u64()
            .filter(|r| *r <= MAX_ID)
            .ok_or(Error::Protocol)?;
        if !v["changed"].is_boolean() {
            return Err(Error::Protocol);
        }
        Ok(Self { epoch, rev })
    }
    pub(super) fn query(&self, seconds: u32) -> Value {
        json!({"epoch":self.epoch,"after_rev":self.rev,"seconds":seconds})
    }
}
/// For an already-authorized session only. Observer and history commands omit this.
pub struct Fence<'a> {
    pub session_id: &'a str,
    pub lease_id: u64,
    pub lease_epoch: u64,
}
#[derive(Serialize)]
pub struct Snapshot {
    pub cursor: Cursor,
    pub participants: Value,
    pub messages_seen: u64,
    pub recent: VecDeque<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests: Option<Vec<Value>>,
}
pub(super) trait Query {
    async fn query(&self, m: &str, p: Value) -> Result<Value>;
}
impl Query for Remote {
    async fn query(&self, m: &str, p: Value) -> Result<Value> {
        self.rpc(m, p).await
    }
}
impl Query for Socket {
    async fn query(&self, m: &str, p: Value) -> Result<Value> {
        self.call(m, p).await
    }
}
async fn scan(c: &impl Query, f: Option<&Fence<'_>>) -> Result<Snapshot> {
    for _ in 0..3 {
        let cursor = Cursor::parse(&c.query("changes.wait", json!({})).await?)?;
        let participants = c.query("participants.list", json!({})).await?;
        if !participants.is_array() {
            return Err(Error::Protocol);
        }
        let mut recent = VecDeque::new();
        let mut after = 0;
        let mut messages_seen = 0;
        // Only retain a bounded tail. Fetch from the start on a new cursor epoch.
        loop {
            let page = c
                .query("messages.list", json!({"after":after,"limit":100}))
                .await?;
            let list = page["messages"]
                .as_array()
                .filter(|v| v.len() <= 100)
                .ok_or(Error::Protocol)?;
            for item in list {
                after = item["seq"]
                    .as_u64()
                    .filter(|n| *n > after && *n <= MAX_ID)
                    .ok_or(Error::Protocol)?;
                let m: em_protocol::Message =
                    serde_json::from_value(item.clone()).map_err(|_| Error::Protocol)?;
                m.validate().map_err(|_| Error::Protocol)?;
                messages_seen += 1;
                if recent.len() == 20 {
                    recent.pop_front();
                }
                recent.push_back(item.clone());
            }
            if !page["more"].as_bool().ok_or(Error::Protocol)? {
                break;
            }
            if list.is_empty() {
                return Err(Error::Protocol);
            }
            tokio::task::yield_now().await;
        }
        let requests = if let Some(f) = f {
            Some(outstanding(c, f).await?)
        } else {
            None
        };
        let final_read = c.query("changes.wait", cursor.query(0)).await?;
        if Cursor::parse(&final_read)? == cursor && final_read["changed"] == false {
            return Ok(Snapshot {
                cursor,
                participants,
                messages_seen,
                recent,
                requests,
            });
        }
    }
    Err(Error::Changed)
}
pub(super) async fn outstanding(c: &impl Query, f: &Fence<'_>) -> Result<Vec<Value>> {
    let mut after = 0;
    let mut requests = Vec::new();
    loop {
        let page=c.query("requests.list",json!({"session_id":f.session_id,"lease_id":f.lease_id,"lease_epoch":f.lease_epoch,"after":after,"limit":50})).await?;
        for req in page["requests"]
            .as_array()
            .filter(|a| a.len() <= 50)
            .ok_or(Error::Protocol)?
        {
            if !req["id"]
                .as_str()
                .is_some_and(|s| em_protocol::id_ok(s, "msg_"))
                || !req["attempt"]
                    .as_u64()
                    .is_some_and(|n| n > 0 && n <= MAX_ID)
                || !matches!(
                    req["state"].as_str(),
                    Some("open" | "accepted" | "uncertain" | "escalated")
                )
                || req.as_object().is_none_or(|x| x.len() != 3)
            {
                return Err(Error::Protocol);
            }
            if requests.len() == 65536 {
                return Err(Error::TooLarge);
            }
            requests.push(req.clone());
        }
        match page.get("next") {
            Some(Value::Null) => return Ok(requests),
            Some(n) => {
                after = n
                    .as_u64()
                    .filter(|v| *v > after && *v <= MAX_ID)
                    .ok_or(Error::Protocol)?
            }
            None => return Err(Error::Protocol),
        }
        tokio::task::yield_now().await;
    }
}
impl Remote {
    pub async fn snapshot(&self, f: Option<&Fence<'_>>) -> Result<Snapshot> {
        if !self.read {
            return Err(Error::Denied);
        }
        tokio::time::timeout(Duration::from_secs(60), scan(self, f))
            .await
            .map_err(|_| Error::Changed)?
    }
}
impl Socket {
    pub async fn snapshot(&self, f: Option<&Fence<'_>>) -> Result<Snapshot> {
        tokio::time::timeout(Duration::from_secs(60), scan(self, f))
            .await
            .map_err(|_| Error::Changed)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Script(RefCell<VecDeque<(&'static str, Value, Value)>>);
    impl Query for Script {
        async fn query(&self, m: &str, p: Value) -> Result<Value> {
            let (method, want, reply) = self.0.borrow_mut().pop_front().unwrap();
            assert_eq!(m, method);
            for (k, v) in want.as_object().unwrap() {
                assert_eq!(&p[k], v)
            }
            Ok(reply)
        }
    }
    #[tokio::test]
    async fn c10_sparse_requests_and_epoch_restart() {
        let mut script = VecDeque::new();
        for epoch in ["a", "b"] {
            let item = |seq: u64| json!({"seq":seq,"v":"em/0.3","thread":"thr_1234567890","id":format!("msg_{seq:010}"),"from":"alice","to":["worker"],"kind":"inform","hops":0,"created_at":"2026-01-01T00:00:00Z","parts":[{"type":"text","text":"ok"}]});
            script.extend([
          ("changes.wait",json!({}),json!({"epoch":epoch,"rev":7,"changed":true})),
          ("participants.list",json!({}),json!([])),
          ("messages.list",json!({"after":0}),json!({"messages":[item(1)],"more":true})),
          ("messages.list",json!({"after":1}),json!({"messages":[item(2)],"more":false})),
          ("requests.list",json!({"after":0,"session_id":"s","lease_id":1,"lease_epoch":2}),json!({"requests":[],"next":256})),
          ("requests.list",json!({"after":256}),json!({"requests":[{"id":"msg_1234567890","state":"uncertain","attempt":1}],"next":null})),
          ("changes.wait",json!({"epoch":epoch,"after_rev":7}),json!({"epoch":"b","rev":7,"changed":epoch=="a"})),
       ])
        }
        let f = Fence {
            session_id: "s",
            lease_id: 1,
            lease_epoch: 2,
        };
        let view = scan(&Script(RefCell::new(script)), Some(&f)).await.unwrap();
        assert_eq!(view.cursor.epoch, "b");
        assert_eq!(view.messages_seen, 2);
        assert_eq!(view.requests.unwrap().len(), 1);
        let stuck = Script(RefCell::new(
            [("requests.list", json!({}), json!({"requests":[],"next":0}))].into(),
        ));
        assert_eq!(outstanding(&stuck, &f).await, Err(Error::Protocol))
    }
}
