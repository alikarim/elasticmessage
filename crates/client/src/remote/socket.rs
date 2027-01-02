use super::*;
use futures_util::{SinkExt, StreamExt};
use std::{collections::HashMap, sync::Arc};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot},
    time::{Instant, timeout, timeout_at},
};
use tokio_tungstenite::{
    client_async_with_config,
    tungstenite::{self, Message, client::IntoClientRequest, protocol::WebSocketConfig},
};

struct Call {
    id: u64,
    body: String,
    until: Instant,
    answer: oneshot::Sender<Result<Value>>,
    _bytes: OwnedSemaphorePermit,
    _wait: Option<OwnedSemaphorePermit>,
}
/// Read-side multiplexing. Each driver owns an isolated set of correlation IDs.
pub struct Socket {
    jobs: mpsc::Sender<Call>,
    closed: tokio::sync::watch::Receiver<Error>,
    bytes: Arc<Semaphore>,
    wait: Arc<Semaphore>,
    next: AtomicU64,
    max: usize,
}
impl Remote {
    /// Observe only. A reconnect starts with a fresh cursor and full scan.
    /// An authorization or replacement close stops this watcher.
    pub async fn watch(&self, mut report: impl FnMut(&Snapshot) -> Result<()>) -> Result<()> {
        let mut remaining = 5;
        loop {
            let result: Result<()> = async {
                let socket = self.socket().await?;
                loop {
                    let view = socket.snapshot(None).await?;
                    report(&view)?;
                    while socket.wait(&view.cursor).await? == view.cursor {}
                }
            }
            .await;
            match result {
                Err(Error::Network | Error::Unavailable | Error::Busy) if remaining > 0 => {
                    let jitter = em_clock::elapsed().subsec_nanos() as u64 % 200;
                    tokio::time::sleep(Duration::from_millis((250 << (5 - remaining)) + jitter))
                        .await;
                    remaining -= 1;
                }
                other => return other,
            }
        }
    }
    pub async fn socket(&self) -> Result<Socket> {
        if !self.read {
            return Err(Error::Denied);
        }
        let ws = timeout(DEADLINE, async {
            let stream = tls::dial(&self.profile, &self.connector).await?;
            let mut req = format!(
                "wss://{}/v0.3/rooms/{}/ws",
                &self.profile.origin[8..],
                self.profile.room
            )
            .into_client_request()
            .map_err(|_| Error::Profile)?;
            req.headers_mut()
                .insert("authorization", self.credential.header());
            req.headers_mut().insert(
                "x-em-incarnation",
                self.profile
                    .incarnation
                    .parse()
                    .map_err(|_| Error::Profile)?,
            );
            let config = limits(self.reply);
            client_async_with_config(req, stream, Some(config))
                .await
                .map(|r| r.0)
                .map_err(|e| match e {
                    tungstenite::Error::Http(r) => wire::status(r.status().as_u16()),
                    _ => Error::Network,
                })
        })
        .await
        .map_err(|_| Error::Network)??;
        Ok(Socket::drive(ws, self.request, self.flight.min(6)))
    }
}

fn limits(reply: usize) -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(reply))
        .max_frame_size(Some(reply))
        .write_buffer_size(0)
        .max_write_buffer_size(REQUEST + 4096)
}

impl Socket {
    fn drive<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static>(
        ws: tokio_tungstenite::WebSocketStream<S>,
        max: usize,
        limit: usize,
    ) -> Self {
        let (jobs, mut rx) = mpsc::channel::<Call>(64);
        let (done, closed) = tokio::sync::watch::channel(Error::Network);

        tokio::spawn(async move {
            let (mut writer, mut reader) = ws.split();
            let mut pending = HashMap::<u64, Call>::new();
            let reason = loop {
                let until = pending
                    .values()
                    .map(|j| j.until)
                    .min()
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(60));
                tokio::select! {
                  _=tokio::time::sleep_until(until),if !pending.is_empty()=>break Error::Network,
                  packet=reader.next()=>match packet{
                    Some(Ok(Message::Text(text)))=>{
                      let Ok(v)=wire::parse(&text) else{break Error::Protocol};
                      let Some(id)=v["id"].as_u64() else{break Error::Protocol};
                      let Some(job)=pending.remove(&id) else{break Error::Protocol};
                      let result=wire::decode(v,id,200);
                      if matches!(result,Err(Error::Protocol)){let _=job.answer.send(result);break Error::Protocol}
                      let _=job.answer.send(result);
                    }
                    Some(Ok(Message::Ping(_)))=>if !matches!(timeout(DEADLINE,writer.flush()).await,Ok(Ok(()))){break Error::Network},
                    Some(Ok(Message::Pong(_)))=>(),
                    Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code)==1008=>break Error::Policy,
                    Some(Ok(Message::Binary(_)|Message::Frame(_)))=>break Error::Protocol,
                    _=>break Error::Network,
                  },
                  job=rx.recv(), if pending.len()<limit=>{
                     let Some(mut j)=job else{break Error::Network};
                     if j.answer.is_closed()||j.until<=Instant::now(){continue}
                     let text=Message::Text(std::mem::take(&mut j.body).into());
                     if !matches!(timeout_at(j.until.min(Instant::now()+DEADLINE),writer.send(text)).await,Ok(Ok(()))){ break Error::Network }
                     pending.insert(j.id,j);
                  }
                }
            };
            done.send_replace(reason);
            rx.close();
            for j in pending.into_values() {
                let _ = j.answer.send(Err(reason));
            }
            while let Some(j) = rx.recv().await {
                let _ = j.answer.send(Err(reason));
            }
        });
        Socket {
            jobs,
            closed,
            bytes: Arc::new(Semaphore::new(2 * 1024 * 1024)),
            wait: Arc::new(Semaphore::new(1)),
            next: AtomicU64::new(1),
            max,
        }
    }
}
impl Socket {
    pub(super) async fn call(&self, method: &str, p: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let waiting = matches!(method, "changes.wait" | "delivery.wait")
            && p["seconds"].as_u64().unwrap_or(0) > 0;
        let body = wire::frame(id, method, p, self.max)?;
        let (answer, receive) = oneshot::channel();
        let until = Instant::now()
            + if waiting {
                Duration::from_secs(35)
            } else {
                DEADLINE
            };
        let permit = self
            .bytes
            .clone()
            .try_acquire_many_owned(body.len() as u32)
            .map_err(|_| Error::Busy)?;
        let wait = if waiting {
            Some(
                self.wait
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| Error::Busy)?,
            )
        } else {
            None
        };
        self.jobs
            .try_send(Call {
                id,
                body,
                until,
                answer,
                _bytes: permit,
                _wait: wait,
            })
            .map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                _ => *self.closed.borrow(),
            })?;
        timeout_at(until, receive)
            .await
            .map_err(|_| Error::Network)?
            .map_err(|_| Error::Network)?
    }
    pub(super) async fn disconnected(&self) -> Error {
        let mut rx = self.closed.clone();
        let _ = rx.changed().await;
        *rx.borrow_and_update()
    }
    pub async fn wait(&self, c: &Cursor) -> Result<Cursor> {
        Cursor::parse(&self.call("changes.wait", c.query(30)).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{DuplexStream, duplex};
    use tokio_tungstenite::{
        WebSocketStream,
        tungstenite::protocol::{
            Role,
            frame::{
                Frame,
                coding::{Data, OpCode},
            },
        },
    };
    async fn pair() -> (Socket, WebSocketStream<DuplexStream>) {
        let (a, b) = duplex(4096);
        let client = WebSocketStream::from_raw_socket(a, Role::Client, Some(limits(REPLY))).await;
        let server = WebSocketStream::from_raw_socket(b, Role::Server, None).await;
        (Socket::drive(client, REQUEST, 6), server)
    }
    #[tokio::test]
    async fn c08_out_of_order_and_cancel() {
        let (socket, mut server) = pair().await;
        let calls = async {
            let (a, b) = tokio::join!(biased;socket.call("first",Value::Null),socket.call("second",Value::Null));
            assert_eq!(a, Ok(json!(1)));
            assert_eq!(b, Ok(json!(2)))
        };
        let echo = async {
            for _ in 0..2 {
                let _ = server.next().await.unwrap().unwrap();
            }
            for id in [2, 1] {
                server
                    .send(Message::Text(
                        json!({"id":id,"result":id}).to_string().into(),
                    ))
                    .await
                    .unwrap()
            }
        };
        tokio::join!(calls, echo);
        assert_eq!(socket.bytes.available_permits(), 2 * 1024 * 1024);
        let c = Cursor {
            rev: 1,
            epoch: "fixture".into(),
        };
        let mut first = Box::pin(socket.wait(&c));
        assert!(
            first
                .as_mut()
                .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
                .is_pending()
        );
        drop(first);
        drop(server);
        timeout(DEADLINE, socket.jobs.closed()).await.unwrap();
        assert_eq!(socket.wait.available_permits(), 1);
    }
    #[tokio::test]
    async fn c09_bounded_queues_and_wait() {
        let (socket, _server) = pair().await;
        let mut pending = vec![];
        // No yield to the driver until both admission tests have run.
        for _ in 0..64 {
            let mut read = Box::pin(socket.call("participants.list", json!({})));
            assert!(
                read.as_mut()
                    .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
                    .is_pending()
            );
            pending.push(read)
        }
        assert_eq!(socket.call("test", Value::Null).await, Err(Error::Busy));
        drop(pending);
        let (s, _server) = pair().await;
        let mut large = vec![];
        for i in 0..8 {
            let size = REQUEST - wire::frame(i + 1, "m", json!(""), REQUEST).unwrap().len();
            let mut call = Box::pin(s.call("m", json!("a".repeat(size))));
            assert!(
                call.as_mut()
                    .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
                    .is_pending()
            );
            large.push(call)
        }
        assert_eq!(s.bytes.available_permits(), 0);
        assert_eq!(s.call("m", json!(null)).await, Err(Error::Busy));
        drop(large);
    }
    #[tokio::test]
    async fn c09_fragment_limit() {
        for size in [REPLY, REPLY + 1] {
            let (s, mut server) = pair().await;
            let send = async {
                server.next().await.unwrap().unwrap();
                let raw = json!({"id":1,"result":""}).to_string();
                let bytes = json!({"id":1,"result":"x".repeat(size-raw.len())})
                    .to_string()
                    .into_bytes();
                assert_eq!(bytes.len(), size);
                for (range, code, last) in [
                    (0..1000, Data::Text, false),
                    (1000..size, Data::Continue, true),
                ] {
                    let frame = Frame::message(bytes[range].to_vec(), OpCode::Data(code), last);
                    let _ = server.send(Message::Frame(frame)).await;
                }
            };
            let (answer, _) = tokio::join!(s.call("m", Value::Null), send);
            assert_eq!(answer.is_ok(), size == REPLY)
        }
    }
}
