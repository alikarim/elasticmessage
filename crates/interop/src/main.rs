//! Conformance run: does a payload that enters as protocol A leave as protocol B with the same hash?
mod cases; mod codec; mod links;
use em_protocol::*;
use anyhow::{Result, anyhow};
use codec::*;
use futures::future::join_all;
use links::Link;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Instant};

struct Report { failed: usize, stages: Vec<Value> }
impl Report {
    fn stage(&mut self, name: &str, checks: usize, fails: Vec<String>) {
        println!("{} {name}: {} of {checks}", if fails.is_empty() && checks > 0 { "PASS" } else { "FAIL" }, checks - fails.len().min(checks));
        for f in fails.iter().take(6) { println!("       {f}"); }
        if fails.len() > 6 { println!("       … and {} more", fails.len() - 6); }
        if checks == 0 { self.failed += 1; }
        self.failed += fails.len();
        self.stages.push(json!({"stage":name,"checks":checks,"failures":fails}));
    }
}
fn has_path(m: &Message) -> bool { m.parts.iter().any(|p| matches!(p, Part::File { path: Some(_), .. })) }
/// The one refusal built into a translation: A2A peers are remote, so local paths are refused.
fn refuses(l: &Link, m: &Message) -> bool { l.name == "a2a" && has_path(m) }
fn diff(a: &Message, b: &Message) -> String {
    let (a, b) = (a.value(), b.value());
    let keys: std::collections::BTreeSet<_> = a.as_object().unwrap().keys().chain(b.as_object().unwrap().keys()).cloned().collect();
    let cut = |v: &Value| v.to_string().chars().take(110).collect::<String>();
    keys.iter().filter(|k| canonical(&a[k.as_str()]) != canonical(&b[k.as_str()])).map(|k| format!("{k}: {} → {}", cut(&a[k.as_str()]), cut(&b[k.as_str()]))).collect::<Vec<_>>().join("; ")
}

/// Sends messages through one link and pairs each with what came out, or with its refusal.
async fn pass(l: &Link, ms: &[Message], blobs: &Blobs) -> Vec<Result<Message>> {
    let mut out = vec![];
    for chunk in ms.chunks(32) {
        // Sent together and paired by id; order has a test of its own.
        let sent = join_all(chunk.iter().map(|m| l.send(m, blobs))).await;
        let (mut got, mut errs) = (BTreeMap::new(), vec![]);
        for _ in sent.iter().filter(|s| s.is_ok()) { match l.recv().await { Ok(m) => { got.insert(m.id.clone(), m); } Err(e) => errs.push(e) } }
        for (m, s) in chunk.iter().zip(sent) {
            out.push(s.and_then(|_| got.remove(&m.id).ok_or_else(|| errs.pop().unwrap_or_else(|| anyhow!("never arrived")))));
        }
    }
    out
}

#[tokio::main]
async fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(String::as_str) == Some("peer") { return links::peer(&a[2]); }
    let num = |i: usize, d: u64| a.get(i).and_then(|x| x.parse().ok()).unwrap_or(d);
    let (random, seed) = (num(1, 200) as usize, num(2, 1));
    let t0 = Instant::now();
    let mut r = Report { failed: 0, stages: vec![] };
    let mut blobs = Blobs::default();
    let cases = cases::good(&mut blobs, random, seed);
    let ms: Vec<Message> = cases.iter().map(|c| c.m.clone()).collect();
    let hashes: Vec<String> = ms.iter().map(Message::hash).collect();
    println!("{} messages ({} hand-picked, {random} random, seed {seed})\n", ms.len(), ms.len() - random);
    std::fs::create_dir_all("report")?;
    std::fs::write("report/vectors.jsonl", ms.iter().zip(&hashes).map(|(m, h)| json!({"sha256":h,"message":serde_json::to_string(m).unwrap()}).to_string() + "\n").collect::<String>())?;

    // 1. The test itself must be able to fail.
    let fails = ms.iter().zip(&cases).filter_map(|(m, c)| m.validate().err().map(|e| format!("{}: {e}", c.name))).collect();
    r.stage("valid messages accepted", ms.len(), fails);
    let bad = cases::bad();
    r.stage("invalid messages refused with the right code", bad.len(), bad.iter().filter_map(|(n, code, m)| match m.validate() { Err(e) if e.code == *code => None, o => Some(format!("{n}: {o:?}")) }).collect());
    let schema = jsonschema::validator_for(&serde_json::from_slice::<Value>(&std::fs::read("schemas/message.schema.json")?)?).map_err(|e| anyhow!("em schema: {e}"))?;
    let mut f: Vec<String> = ms.iter().zip(&cases).filter_map(|(m, c)| schema.validate(&m.value()).err().map(|e| format!("{}: {}", c.name, e.to_string().chars().take(160).collect::<String>()))).collect();
    // A schema cannot count depth, total size or number precision; everything else must agree.
    let only_code = ["one level too deep", "integer a double cannot hold"];
    f.extend(bad.iter().filter(|b| schema.is_valid(&b.2.value()) != only_code.contains(&b.0)).map(|b| format!("{}: schema and code disagree", b.0)));
    r.stage("em schema and code agree", ms.len() + bad.len(), f);
    // Not only chosen cases: every single change to every hand-picked message, judged by both.
    let (mut n, mut f) = (0, vec![]);
    for c in &cases[..cases.len() - random] { mutate(&c.m.value(), &mut |v| {
        let code = serde_json::from_value::<Message>(v.clone()).map_err(|e| e.to_string()).and_then(|m| m.validate().map_err(|e| e.to_string()));
        if code.as_ref().is_err_and(|e| e.contains("too large") || e.contains("not exact") || e.contains("nested")) { return; }
        n += 1;
        if code.is_ok() != schema.is_valid(v) { f.push(format!("{}: code says {code:?}, schema says {:?}", c.name, schema.validate(v).map_err(|e| e.to_string().chars().take(120).collect::<String>()))); }
    }); }
    f.sort(); f.dedup_by_key(|x| x.split_once(": ").map(|y| y.1.to_string()));
    r.stage("em schema and code agree on altered messages", n, f);
    let (mut n, mut same) = (0, vec![]);
    for (c, h) in cases.iter().zip(&hashes) { mutate(&c.m.value(), &mut |v| { n += 1; if sha(&canonical(v)) == *h { same.push(format!("{}: change not noticed", c.name)); } }); }
    r.stage("hash notices any single change", n, same);
    let sab = sabotage();
    let mut missed = vec![];
    for (name, f) in &sab {
        let caught = ms.iter().zip(&hashes).filter(|(m, h)| { let mut x = (*m).clone(); f(&mut x); x.hash() != **h }).count();
        if caught == 0 { missed.push(format!("{name}: no message exposes it")); }
    }
    r.stage("deliberately broken translators caught", sab.len(), missed);

    // 2. Frames against the protocols' own schemas.
    let codecs: Vec<(&str, Box<dyn Codec>)> = vec![("mcp", Box::new(Mcp)), ("a2a", Box::new(A2a)), ("acp", Box::new(Acp)), ("cloudevents", Box::new(CloudEvents)), ("ag-ui", Box::new(AgUi))];
    let mut native = BTreeMap::new();
    for (name, c) in &codecs {
        if let Some((file, def, at)) = c.official() {
            let val = official(file, def)?;
            let (mut n, mut f) = (0, vec![]);
            for (case, m) in cases.iter().zip(&ms) {
                let Ok(w) = c.encode(m, &blobs) else { continue };
                let v: Value = serde_json::from_slice(&w)?;
                n += 1;
                if let Err(e) = val.validate(v.pointer(at).unwrap()) { f.push(format!("{}: {} at {}", case.name, e.to_string().chars().take(160).collect::<String>(), e.instance_path())); }
            }
            // Control: the same schema must refuse an empty object.
            n += 1;
            if *name != "a2a" && val.is_valid(&json!({})) { f.push("schema accepts {}".into()); }
            if *name == "a2a" && val.is_valid(&json!({"message":{"partz":[]}})) { f.push("schema accepts an unknown field".into()); }
            r.stage(&format!("{name} frames valid under the official schema"), n, f);
        }
        // 3. What a peer without em support still receives.
        let (fields, mut ok, mut all, mut f) = (c.native().unwrap(), 0, 0, vec![]);
        for (case, m) in cases.iter().zip(&ms) {
            let Ok(w) = c.encode(m, &blobs) else { continue };
            let (got, want) = (c.decode(&w, &mut Blobs::default(), false)?, m.value());
            all += 1;
            for k in got.keys().filter(|k| !fields.contains(&k.as_str())) { f.push(format!("{}: undeclared {k}", case.name)); }
            for k in fields { let same = got.get(*k).is_some_and(|g| canonical(g) == canonical(&want[*k])); if *k == "parts" { ok += same as usize; } else if !same { f.push(format!("{}: {k} changed", case.name)); } }
        }
        r.stage(&format!("{name} native fields intact for a peer without em"), all, f);
        native.insert(*name, json!({"fields":fields,"content_intact":ok,"of":all}));
    }

    // 4. The matrix.
    let links = links::all().await?;
    println!("\n{} protocols: {}\n", links.len(), links.iter().map(|l| l.name).collect::<Vec<_>>().join(", "));
    let entered = join_all(links.iter().map(|l| async { (l.clone(), pass(l, &ms, &blobs).await) })).await;
    let (mut checks, mut refused, mut fails, mut grid) = (0, 0, vec![], BTreeMap::<&str, BTreeMap<&str, usize>>::new());
    for (a, got) in &entered {
        // What the hub holds after protocol A. Only this goes on to protocol B.
        let mut held = vec![];
        for (i, g) in got.iter().enumerate() {
            match g {
                Ok(m) if refuses(a, &ms[i]) => fails.push(format!("into {}: {} should be refused, got {}", a.name, cases[i].name, m.id)),
                Ok(m) => held.push((i, m.clone())),
                Err(_) if refuses(a, &ms[i]) => {}
                Err(e) => fails.push(format!("into {}: {}: {e:#}", a.name, cases[i].name)),
            }
        }
        let batch: Vec<Message> = held.iter().map(|x| x.1.clone()).collect();
        for (b, out) in join_all(links.iter().filter(|b| b.name != a.name).map(|b| async { (b.clone(), pass(b, &batch, &blobs).await) })).await {
            let mut good = 0;
            for ((i, _), o) in held.iter().zip(out) {
                checks += 1;
                match o {
                    Ok(m) if m.hash() == hashes[*i] && !refuses(&b, &m) => good += 1,
                    Err(e) if refuses(&b, &ms[*i]) && e.downcast_ref::<Refusal>().is_some_and(|x| x.code == "unsupported_part") => { good += 1; refused += 1 }
                    Ok(m) => fails.push(format!("{} → {}: {}: {}", a.name, b.name, cases[*i].name, diff(&ms[*i], &m))),
                    Err(e) => fails.push(format!("{} → {}: {}: {e:#}", a.name, b.name, cases[*i].name)),
                }
            }
            grid.entry(a.name).or_default().insert(b.name, good);
        }
    }
    r.stage(&format!("A → em → B, {} pairs, hash in = hash out", links.len() * (links.len() - 1)), checks, fails);
    println!("       of these, {refused} are local paths correctly refused by A2A, not hash matches");

    // Control: the same comparison, over a live link, with a translator that is wrong on purpose.
    let mut missed = vec![];
    let wrong = ["trims text", "floats as 32-bit", "loses line range", "failed becomes decline", "loses reply_to"];
    for (name, f) in sabotage().into_iter().filter(|s| wrong.contains(&s.0)) {
        let (l, _) = links::http("a2a", Arc::new(Broken(A2a, f)), "application/json").await?;
        let caught = pass(&l, &ms, &blobs).await.iter().zip(&hashes).filter(|(o, h)| o.as_ref().is_ok_and(|m| m.hash() != **h)).count();
        if caught == 0 { missed.push(format!("{name}: passed unnoticed")); }
    }
    r.stage("broken A2A translator caught on a live link", wrong.len(), missed);

    // 5. Plain HTTP client that has never heard of em → every protocol.
    let (url, inbox) = links::plain_http_in().await?;
    let http = reqwest::Client::new();
    let mut bodies: Vec<(String, &str, Vec<u8>)> = cases::TEXTS.iter().map(|(n, x)| (n.to_string(), "text/plain; charset=utf-8", x.as_bytes().to_vec())).collect();
    bodies.extend([("empty body", "text/plain; charset=utf-8", vec![]), ("long text", "text/plain; charset=utf-8", "ə".repeat(50_000).into_bytes()), ("broken UTF-8", "text/plain; charset=utf-8", vec![b'a', 0xff]),
        ("spaced JSON", "application/json", b"{ \"b\" : 1.0,\n \"a\" : [1e2, null] }".to_vec()), ("JSON with a 64-bit integer", "application/json", b"{\"id\":9007199254740993}".to_vec()), ("broken JSON", "application/json", b"{\"a\":".to_vec()),
        ("JSON with a repeated key", "application/json", b"{\"a\":1,\"a\":2}".to_vec()), ("binary", "image/png", (0..=255).cycle().take(100_000).collect())].map(|(n, t, b)| (n.to_string(), t, b)));
    let (mut checks, mut fails) = (0, vec![]);
    for (name, ctype, body) in &bodies {
        http.post(&url).header("content-type", *ctype).body(body.clone()).send().await?.error_for_status()?;
        let (m, store) = inbox.lock().await.recv().await.unwrap();
        for l in links.iter().filter(|l| l.name != "http") {
            checks += 1;
            let r: Result<()> = async {
                l.send(&m, &store).await?;
                let (got, bytes) = l.recv_with_blobs().await?;
                let ok = match &got.parts[0] {
                    Part::Text { text } => sha(text.as_bytes()) == sha(body),
                    // JSON is compared by meaning: spacing and key order are not kept.
                    Part::Data { data, .. } => sha(&canonical(data)) == sha(&canonical(&serde_json::from_slice(body)?)),
                    Part::File { blob: Some(k), .. } => *k == format!("sha256:{}", sha(body)) && bytes.0.get(k).is_none_or(|b| b == body),
                    _ => false,
                };
                if ok { Ok(()) } else { Err(anyhow!("payload changed")) }
            }.await;
            if let Err(e) = r { fails.push(format!("http → {}: {name}: {e:#}", l.name)); }
        }
    }
    r.stage("raw HTTP body → em → every other protocol, payload hash", checks, fails);

    // 6. One message through every protocol in turn, in shuffled order.
    let mut rng = cases::Rng(seed ^ 0xC4A1);
    let (mut checks, mut fails) = (0, vec![]);
    for _ in 0..5 {
        let mut order: Vec<_> = links.clone();
        for i in (1..order.len()).rev() { order.swap(i, rng.below(i + 1)); }
        let idx: Vec<usize> = (0..ms.len()).filter(|i| !has_path(&ms[*i])).collect();
        let mut cur: Vec<Message> = idx.iter().map(|i| ms[*i].clone()).collect();
        let mut broke = None;
        for l in &order {
            match pass(l, &cur, &blobs).await.into_iter().collect::<Result<Vec<_>>>() { Ok(n) => cur = n, Err(e) => { broke = Some(format!("at {}: {e:#}", l.name)); break; } }
        }
        checks += idx.len();
        if let Some(b) = broke { fails.push(b); continue; }
        for (i, m) in idx.iter().zip(&cur) { if m.hash() != hashes[*i] { fails.push(format!("{}: {}", cases[*i].name, diff(&ms[*i], m))); } }
    }
    r.stage(&format!("chain through all {} protocols, 5 orders", links.len()), checks, fails);

    // 7. Delivery behaviour.
    let burst: Vec<Message> = (0..300).map(|i| { let mut m = ms[0].clone(); m.id = format!("msg_BURST{i:08}"); m.seq = i + 1; m }).collect();
    let res = join_all(links.iter().map(|l| { let (burst, blobs) = (&burst, &blobs); async move {
        let send = async { for m in burst { l.send(m, blobs).await?; } anyhow::Ok(()) };
        let recv = async { let mut v = vec![]; for _ in burst { v.push(l.recv().await?.seq); } anyhow::Ok(v) };
        match tokio::try_join!(send, recv) { Ok((_, v)) if v.iter().copied().eq(1..=300) && l.quiet().await => None, Ok((_, v)) => Some(format!("{}: order or count wrong, first {:?}", l.name, &v[..5])), Err(e) => Some(format!("{}: {e:#}", l.name)) }
    }})).await;
    r.stage("300 in a burst: all arrive, once, in order", links.len(), res.into_iter().flatten().collect());
    let res = join_all(links.iter().map(|l| { let blobs = &blobs; let m = &burst[0]; async move {
        let mut changed = m.clone(); changed.parts = vec![Part::Text { text: "changed".into() }];
        let mut inbox = Inbox::default(); let mut seen = vec![];
        for x in [m, m, &changed] { if let Err(e) = l.send(x, blobs).await { return Some(format!("{}: {e:#}", l.name)); } match l.recv().await { Ok(g) => seen.push(inbox.accept(&g)), Err(e) => return Some(format!("{}: {e:#}", l.name)) } }
        (seen != [Seen::New, Seen::Duplicate, Seen::Conflict]).then(|| format!("{}: {seen:?}", l.name))
    }})).await;
    r.stage("repeat ignored, same id with new content flagged", links.len(), res.into_iter().flatten().collect());
    let res = join_all(links.iter().map(|l| { let (ms, blobs, hashes) = (&ms, &blobs, &hashes); async move {
        // Eight senders at once on one link.
        let idx: Vec<usize> = (0..ms.len()).filter(|i| !has_path(&ms[*i])).collect();
        let sends = join_all((0..8).map(|k| { let idx = &idx; async move { for i in idx.iter().skip(k).step_by(8) { l.send(&ms[*i], blobs).await?; } anyhow::Ok(()) } }));
        let recv = async { let mut v = vec![]; for _ in &idx { v.push(l.recv().await?.hash()); } anyhow::Ok(v) };
        let (s, v) = tokio::join!(sends, recv);
        if let Some(Err(e)) = s.into_iter().find(|x| x.is_err()) { return Some(format!("{}: {e:#}", l.name)); }
        let mut want: Vec<_> = idx.iter().map(|i| hashes[*i].clone()).collect(); want.sort();
        match v { Ok(mut v) => { v.sort(); (v != want).then(|| format!("{}: messages mixed up", l.name)) } Err(e) => Some(format!("{}: {e:#}", l.name)) }
    }})).await;
    r.stage("eight senders at once: nothing mixed up", links.len(), res.into_iter().flatten().collect());
    r.stage("reconnect resumes; a gap is reported", 3, resume(&burst).await?);
    r.stage("webhook with an altered body refused", 1, tampered(&ms[0]).await?);

    println!("\nContent that reaches a peer WITHOUT em support (the hash results above need em on both ends):");
    for (k, v) in &native { println!("  {k:<12} content intact {}/{}, fields {}", v["content_intact"], v["of"], v["fields"]); }
    let secs = t0.elapsed().as_secs_f32();
    std::fs::write("report/report.json", serde_json::to_vec_pretty(&json!({"messages":ms.len(),"seed":seed,"seconds":secs,"failed":r.failed,"stages":r.stages,"native":native,"passed_per_pair":grid}))?)?;
    println!("\n{} in {secs:.1} s", if r.failed == 0 { "ALL PASSED".into() } else { format!("{} FAILURES", r.failed) });
    links::tidy();
    std::process::exit((r.failed > 0) as i32)
}

async fn resume(burst: &[Message]) -> Result<Vec<String>> {
    let log = Arc::new(links::Log::default());
    let url = links::sse_server(log.clone()).await?;
    let mut f = vec![];
    let push = |r: std::ops::Range<usize>| { let log = log.clone(); let b = &burst[r]; async move { for m in b { log.push(serde_json::to_vec(m).unwrap()).await; } } };
    push(0..10).await;
    let mut c = links::sse_client(url.clone(), 0).await?;
    let mut ids = vec![];
    for _ in 0..5 { ids.push(c.recv().await.unwrap().0); }
    drop(c);
    push(10..20).await;
    let mut c = links::sse_client(url.clone(), 5).await?;
    for _ in 0..15 { let e = c.recv().await.unwrap(); if e.1 != "message" { f.push("gap reported where there was none".into()); } ids.push(e.0); }
    if !ids.iter().copied().eq(1..=20) { f.push(format!("resumed as {ids:?}")); }
    log.items.lock().await.drain(..8);
    let mut c = links::sse_client(url, 5).await?;
    if c.recv().await.unwrap().1 != "truncated" { f.push("deleted messages not reported".into()); }
    Ok(f)
}
async fn tampered(m: &Message) -> Result<Vec<String>> {
    let (_l, url) = links::http("webhook", Arc::new(EmJson), "application/json").await?;
    let good = EmJson.encode(m, &Blobs::default())?;
    let mut bad = good.clone(); let p = bad.len() / 2; bad[p] ^= 1;
    let s = reqwest::Client::new().post(url).header("content-type", "application/json").header("x-em-signature", links::sign(&good)).body(bad).send().await?.status();
    Ok(if s == 401 { vec![] } else { vec![format!("status {s}")] })
}
fn official(file: &str, def: &str) -> Result<jsonschema::Validator> {
    let mut d: Value = serde_json::from_slice(&std::fs::read(format!("tests/official/{file}"))?)?;
    if !def.is_empty() {
        let keep = ["$schema", "$defs", "definitions"];
        let o = d.as_object_mut().unwrap();
        o.retain(|k, _| keep.contains(&k.as_str()));
        let at = if o.contains_key("$defs") { "$defs" } else { "definitions" };
        let key = o[at].as_object().unwrap().keys().find(|k| k.replace(' ', "") == def).ok_or_else(|| anyhow!("{def} not in {file}"))?.replace(' ', "%20");
        o.insert("$ref".into(), json!(format!("#/{at}/{key}")));
    }
    jsonschema::validator_for(&d).map_err(|e| anyhow!("{file}: {e}"))
}
/// Calls `f` with every version of `v` that has one leaf changed or one entry removed.
fn mutate(v: &Value, f: &mut dyn FnMut(&Value)) {
    fn walk(root: &mut Value, at: String, f: &mut dyn FnMut(&Value)) {
        let old = root.pointer(&at).unwrap().clone();
        let mut put = |x: Value| { *root.pointer_mut(&at).unwrap() = x; f(root); *root.pointer_mut(&at).unwrap() = old.clone(); };
        match &old {
            Value::Object(o) => {
                for k in o.keys() { let mut x = o.clone(); x.remove(k); put(Value::Object(x)); }
                for k in o.keys() { walk(root, format!("{at}/{}", k.replace('~', "~0").replace('/', "~1")), f); }
            }
            Value::Array(a) => {
                for i in 0..a.len().min(20) { let mut x = a.clone(); x.remove(i); put(Value::Array(x)); }
                if let Some(x) = a.first() { let mut y = a.clone(); y.push(x.clone()); put(Value::Array(y)); }
                for i in 0..a.len().min(20) { walk(root, format!("{at}/{i}"), f); }
            }
            Value::String(s) => { put(json!(format!("{s} "))); if !s.is_empty() { put(json!(s.chars().skip(1).collect::<String>())); } }
            Value::Number(n) => { put(json!(if n.as_f64() == Some(7.0) { 8 } else { 7 })); if n.as_f64() != Some(0.0) { put(json!(0)); } }
            Value::Bool(b) => put(json!(!b)),
            Value::Null => put(json!(false)),
        }
    }
    walk(&mut v.clone(), String::new(), f);
}
type Break = Box<dyn Fn(&mut Message) + Send + Sync>;
struct Broken(A2a, Break);
impl Codec for Broken {
    fn encode(&self, m: &Message, b: &Blobs) -> Result<Vec<u8>> { let mut m = m.clone(); (self.1)(&mut m); self.0.encode(&m, b) }
    fn decode(&self, w: &[u8], b: &mut Blobs, aware: bool) -> Result<codec::Fields> { self.0.decode(w, b, aware) }
}
fn sabotage() -> Vec<(&'static str, Break)> {
    fn texts(m: &mut Message, f: &dyn Fn(&str) -> String) { for p in &mut m.parts { if let Part::Text { text } = p { *text = f(text); } } }
    fn data(m: &mut Message, f: &dyn Fn(&mut Value)) {
        fn go(v: &mut Value, f: &dyn Fn(&mut Value)) { f(v); match v { Value::Array(a) => a.iter_mut().for_each(|x| go(x, f)), Value::Object(o) => o.values_mut().for_each(|x| go(x, f)), _ => {} } }
        for p in &mut m.parts { if let Part::Data { data, .. } = p { go(data, f); } }
    }
    vec![
        ("trims text", Box::new(|m| texts(m, &|t| t.trim().into()))), ("CRLF to LF", Box::new(|m| texts(m, &|t| t.replace("\r\n", "\n")))), ("composes accents", Box::new(|m| texts(m, &|t| t.replace("e\u{301}", "é")))),
        ("drops NUL", Box::new(|m| texts(m, &|t| t.replace('\0', "")))), ("strips BOM", Box::new(|m| texts(m, &|t| t.trim_start_matches('\u{feff}').into()))), ("cuts at 4096", Box::new(|m| texts(m, &|t| t.chars().take(4096).collect()))),
        ("16-bit characters only", Box::new(|m| texts(m, &|t| t.replace(|c: char| c as u32 > 0xffff, "\u{fffd}")))), ("unescapes HTML", Box::new(|m| texts(m, &|t| t.replace("&amp;", "&")))),
        ("floats as 32-bit", Box::new(|m| data(m, &|v| if let Some(f) = v.as_f64() { *v = json!(f as f32 as f64) }))), ("drops null values", Box::new(|m| data(m, &|v| if let Value::Object(o) = v { o.retain(|_, x| !x.is_null()) }))),
        ("null becomes empty", Box::new(|m| data(m, &|v| if v.is_null() { *v = json!("") }))), ("empty object becomes null", Box::new(|m| data(m, &|v| if *v == json!({}) { *v = Value::Null }))), ("numeric strings to numbers", Box::new(|m| data(m, &|v| if let Some(n) = v.as_str().and_then(|s| s.parse::<i32>().ok()) { *v = json!(n) }))),
        ("drops __proto__", Box::new(|m| data(m, &|v| if let Value::Object(o) = v { o.remove("__proto__"); }))), ("drops the last part", Box::new(|m| { if m.parts.len() > 1 { m.parts.pop(); } })), ("groups parts by type", Box::new(|m| m.parts.sort_by_key(|p| !matches!(p, Part::Text { .. })))),
        ("merges equal parts", Box::new(|m| { let mut s: Vec<Part> = vec![]; m.parts.retain(|p| { let n = !s.contains(p); s.push(p.clone()); n }) })), ("loses media type", Box::new(|m| for p in &mut m.parts { if let Part::Url { media_type, .. } | Part::Data { media_type, .. } = p { *media_type = None } })),
        ("loses line range", Box::new(|m| for p in &mut m.parts { if let Part::File { lines, .. } = p { *lines = None } })), ("failed becomes decline", Box::new(|m| if m.kind == Kind::Failed { m.kind = Kind::Decline })), ("loses meta", Box::new(|m| m.meta.clear())), ("loses reply_to", Box::new(|m| m.reply_to = None)),
        ("loses timing", Box::new(|m| m.timing = Timing::Soon)), ("loses expiry", Box::new(|m| m.expires_in_s = None)), ("keeps one receiver", Box::new(|m| m.to.truncate(1))), ("time to UTC", Box::new(|m| if m.created_at.ends_with("+04:00") { m.created_at = "2026-12-21T06:15:00.123456Z".into() })),
    ]
}

#[cfg(test)]
mod sdk;
