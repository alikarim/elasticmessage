use super::*;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Request,
    body::Bytes,
    client::conn::http1,
    header::{AUTHORIZATION, CONTENT_TYPE, HOST},
};
use hyper_util::rt::TokioIo;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::collections::HashSet;

// Check duplicate names at every depth, including alternate JSON escapes.
// em_protocol::read independently enforces the shared numeric constraints.
struct Unique;
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        d.deserialize_any(Unique)
    }
}
impl<'de> Visitor<'de> for Unique {
    type Value = Self;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unambiguous JSON")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> std::result::Result<Self, M::Error> {
        let mut keys = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(de::Error::custom("duplicate key"));
            }
            map.next_value::<Self>()?;
        }
        Ok(self)
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> std::result::Result<Self, S::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_unit<E>(self) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> std::result::Result<Self, E> {
        Ok(self)
    }
}
pub(super) fn parse(raw: &str) -> Result<Value> {
    serde_json::from_str::<Unique>(raw).map_err(|_| Error::Protocol)?;
    em_protocol::read(raw).map_err(|_| Error::Protocol)
}
pub(super) fn frame(id: u64, method: &str, p: Value, max: usize) -> Result<String> {
    if id > MAX_ID {
        return Err(Error::Protocol);
    }
    let s = json!({"v":em_protocol::VERSION,"id":id,"method":method,"params":p}).to_string();
    if s.len() > max {
        Err(Error::TooLarge)
    } else {
        Ok(s)
    }
}
pub(super) fn status(s: u16) -> Error {
    match s {
        401 => Error::Credential,
        403 => Error::Denied,
        409 => Error::Conflict,
        413 => Error::TooLarge,
        429 => Error::Busy,
        503 => Error::Unavailable,
        _ => Error::Protocol,
    }
}
pub(super) fn decode(mut v: Value, id: u64, code: u16) -> Result<Value> {
    let unbound = v.get("id") == Some(&Value::Null);
    if (!unbound && v["id"] != id)
        || v.get("v").is_some_and(|x| x != em_protocol::VERSION)
        || v.get("result").is_some() == v.get("error").is_some()
    {
        return Err(Error::Protocol);
    }
    if let Some(r) = v.get_mut("result") {
        return if !unbound && code == 200 {
            Ok(r.take())
        } else {
            Err(Error::Protocol)
        };
    }
    let e = &v["error"];
    let data = &e["data"];
    let name = data["name"].as_str().ok_or(Error::Protocol)?;
    if !e["message"].is_string() || e["code"] != em_protocol::number(name) {
        return Err(Error::Protocol);
    }
    let reason = data["reason"].as_str();
    let error = match (name, reason) {
        ("denied", Some("stale_epoch")) if unbound => Error::Binding,
        ("denied", Some("stale_epoch")) => Error::Stale,
        ("denied", _) => Error::Denied,
        ("unauthenticated", _) => Error::Credential,
        ("conflict", Some("not_applied")) => Error::NotApplied,
        ("conflict", _) => Error::Conflict,
        ("too_large", _) => Error::TooLarge,
        ("rate_limited", _) => Error::Busy,
        ("unavailable", _) => Error::Unavailable,
        ("internal", _) => Error::Unavailable,
        (
            "invalid"
            | "unknown_recipient"
            | "ambiguous_recipient"
            | "not_open"
            | "not_yours"
            | "hop_limit"
            | "unknown_method",
            _,
        ) if !unbound && code == 200 => Error::Rejected,
        _ => Error::Protocol,
    };
    Err(error)
}
impl Remote {
    pub(super) async fn http(&self, call: Option<(u64, String)>) -> Result<Value> {
        self.exchange(call, None).await
    }
    pub(super) async fn exchange(
        &self,
        call: Option<(u64, String)>,
        note: Option<(&str, String)>,
    ) -> Result<Value> {
        tokio::time::timeout(DEADLINE, async {
            let tls = tls::dial(&self.profile, &self.connector).await?;
            let (mut tx, conn) = http1::Builder::new()
                .max_buf_size(32768)
                .handshake(TokioIo::new(tls))
                .await
                .map_err(|_| Error::Network)?;
            let request = Request::builder()
                .header(HOST, &self.profile.origin[8..])
                .header("connection", "close");
            let (id, req) = match call {
                Some((id, s)) => (
                    Some(id),
                    request
                        .method("POST")
                        .uri(format!("/v0.3/rooms/{}/rpc", self.profile.room))
                        .header(AUTHORIZATION, self.credential.header())
                        .header("X-EM-Incarnation", &self.profile.incarnation)
                        .header(CONTENT_TYPE, "application/json")
                        .body(Full::new(Bytes::from(s))),
                ),
                None if note.is_some() => {
                    let (key, body) = note.ok_or(Error::Protocol)?;
                    if body.len() > self.request {
                        return Err(Error::TooLarge);
                    }
                    (
                        None,
                        request
                            .method("POST")
                            .uri(format!("/v0.3/rooms/{}/reconciliation", self.profile.room))
                            .header(AUTHORIZATION, self.credential.header())
                            .header("X-EM-Incarnation", &self.profile.incarnation)
                            .header("Idempotency-Key", key)
                            .header(CONTENT_TYPE, "application/json")
                            .body(Full::new(Bytes::from(body))),
                    )
                }
                None => (
                    None,
                    request
                        .uri("/v0.3/capabilities")
                        .body(Full::new(Bytes::new())),
                ),
            };
            let req = req.map_err(|_| Error::Profile)?;
            // Keep the driver scoped to the call, including cancellations and timeouts.
            let receive = async {
                let response = tx.send_request(req).await.map_err(|_| Error::Network)?;
                let code = response.status().as_u16();
                if !matches!(code, 200 | 401 | 403 | 409 | 413 | 429 | 503) {
                    return Err(Error::Protocol);
                }
                if code != 200 && !matches!(code, 403 | 409) {
                    return Err(status(code));
                }
                let body = Limited::new(response.into_body(), self.reply)
                    .collect()
                    .await
                    .map_err(|_| Error::Protocol)?
                    .to_bytes();
                let value = parse(std::str::from_utf8(&body).map_err(|_| Error::Protocol)?)?;
                match id {
                    Some(id) => decode(value, id, code),
                    None if code == 200 => Ok(value),
                    _ => Err(status(code)),
                }
            };
            tokio::pin!(receive);
            tokio::select! {biased; r=&mut receive=>r,_=conn=>receive.await}
        })
        .await
        .map_err(|_| Error::Network)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c08_reply_binding() {
        let err = |id: Value, reason: &str| json!({"id":id,"error":{"code":-32005,"message":"denied","data":{"name":"denied","reason":reason}}});
        assert_eq!(
            decode(err(Value::Null, "stale_epoch"), 1, 403),
            Err(Error::Binding)
        );
        assert_eq!(
            decode(err(json!(1), "stale_epoch"), 1, 403),
            Err(Error::Stale)
        );
        assert_eq!(decode(err(json!(1), ""), 1, 200), Err(Error::Denied));
        assert_eq!(
            decode(json!({"id":1,"result":null}), 1, 200),
            Ok(Value::Null)
        );
        for reply in [
            json!({"id":1,"result":null,"error":null}),
            json!({"id":1,"v":"em/0.2","result":{}}),
            json!({"id":2,"result":{}}),
            json!({"id":null,"result":{}}),
        ] {
            assert_eq!(decode(reply, 1, 200), Err(Error::Protocol));
        }
        for s in [
            r#"{"id":1,"\u0069d":1}"#,
            r#"{"result":{"id":1,"id":2}}"#,
            r#"{"id":9007199254740993}"#,
        ] {
            assert!(parse(s).is_err())
        }
    }
    #[test]
    fn c09_exact_request_bound() {
        let overhead = frame(1, "m", json!(""), REQUEST).unwrap().len();
        assert_eq!(
            frame(1, "m", json!("x".repeat(REQUEST - overhead)), REQUEST)
                .unwrap()
                .len(),
            REQUEST
        );
        assert_eq!(
            frame(1, "m", json!("x".repeat(REQUEST - overhead + 1)), REQUEST),
            Err(Error::TooLarge)
        );
    }
    #[test]
    fn c13_transport_errors() {
        for (s, e) in [
            (401, Error::Credential),
            (403, Error::Denied),
            (409, Error::Conflict),
            (413, Error::TooLarge),
            (429, Error::Busy),
            (503, Error::Unavailable),
            (302, Error::Protocol),
        ] {
            assert_eq!(status(s), e)
        }
        assert_eq!(
            decode(
                json!({"id":2,"error":{"code":-32006,"message":"conflict","data":{"name":"conflict","reason":"not_applied"}}}),
                2,
                409
            ),
            Err(Error::NotApplied)
        );
    }
}
