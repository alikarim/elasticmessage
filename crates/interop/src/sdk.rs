//! Opt-in because the host needs the Python SDKs in tests/sdk.
use super::*;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
#[ignore = "requires the pinned Python SDKs"]
fn official_sdk_roundtrips() -> Result<()> {
    let mut blobs = Blobs::default();
    let cases: Vec<_> = cases::good(&mut blobs, 0, 1)
        .into_iter()
        .filter(|c| c.name.starts_with("text: ") || c.name == "blob: with lines")
        .collect();
    assert_eq!(cases.len(), cases::TEXTS.len() + 3);
    let codecs: [(&str, &dyn Codec); 2] = [("a2a", &A2a), ("mcp", &Mcp)];
    let mut input = json!({});
    for (name, codec) in codecs {
        let mut frames = Vec::<Value>::new();
        for case in &cases {
            frames.push(serde_json::from_slice(&codec.encode(&case.m, &blobs)?)?);
        }
        input[name] = Value::Array(frames);
    }
    let mut child = Command::new("python3")
        .arg("../../tests/sdk/roundtrip.py")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&input)?)?;
    let output = child.wait_with_output()?;
    anyhow::ensure!(output.status.success(), "SDK process failed");
    let replies: Value = serde_json::from_slice(&output.stdout)?;
    for (name, codec) in codecs {
        let frames = replies[name].as_array().unwrap();
        assert_eq!(frames.len(), cases.len());
        for (frame, case) in frames.iter().zip(&cases) {
            let received = codec.read(&serde_json::to_vec(frame)?, &mut Blobs::default())?;
            assert_eq!(received.hash(), case.m.hash(), "{name}: {}", case.name);
        }
        println!("{name}: {} hashes match", cases.len());
    }
    Ok(())
}

#[test]
fn a2a_protobuf_numbers_must_be_exact_unsigned_integers() -> Result<()> {
    let mut blobs = Blobs::default();
    let m = &cases::good(&mut blobs, 0, 1)[0].m;
    let mut frame: Value = serde_json::from_slice(&A2a.encode(m, &blobs)?)?;
    let read = |frame: &Value| A2a.read(&serde_json::to_vec(frame)?, &mut Blobs::default());
    for n in [1.5, -1.0, 9_007_199_254_740_992.0] {
        frame["params"]["message"]["metadata"][EXT]["seq"] = json!(n);
        assert!(read(&frame).is_err());
    }
    frame["params"]["message"]["metadata"][EXT]["seq"] = json!(1.0);
    assert_eq!(read(&frame)?.seq, 1);
    frame["params"]["message"]["metadata"][EXT]["hops"] = json!(4_294_967_296.0);
    assert!(read(&frame).is_err());
    Ok(())
}
