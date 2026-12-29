use super::*;

#[test]
fn current_and_mislabeled_frames_preserve_line_ranges() -> Result<()> {
    let mut blobs = Blobs::default();
    let m = crate::cases::good(&mut blobs, 0, 0)
        .into_iter()
        .find(|case| case.name == "blob: with lines")
        .unwrap()
        .m;
    let expected = format!(
        "https://elasticmessage.com/ext/em/v{}",
        VERSION.strip_prefix("em/").unwrap()
    );
    assert_eq!(EXT, expected);
    let encoded = String::from_utf8(A2a.encode(&m, &blobs)?)?;
    let wire: Value = serde_json::from_str(&encoded)?;
    let msg = &wire["params"]["message"];
    assert_eq!(msg["extensions"], json!([EXT]));
    assert_eq!(msg["metadata"][EXT]["v"], VERSION);
    assert!(msg["parts"][0]["metadata"][EXT]["lines"].is_string());
    let old = encoded.replace(EXT, LEGACY_EXT);
    for frame in [&encoded, &old] {
        assert_eq!(
            A2a.read(frame.as_bytes(), &mut Blobs::default())?.value(),
            m.value()
        );
        let wrong = frame.replace(VERSION, "em/0.2");
        assert!(A2a.read(wrong.as_bytes(), &mut Blobs::default()).is_err());
    }
    let mut mixed = wire.clone();
    mixed["params"]["message"]["extensions"] = json!([LEGACY_EXT]);
    assert!(
        A2a.read(&serde_json::to_vec(&mixed)?, &mut Blobs::default())
            .is_err()
    );
    let mut mixed = wire;
    mixed["params"]["message"]["metadata"][LEGACY_EXT] = json!({});
    assert!(
        A2a.read(&serde_json::to_vec(&mixed)?, &mut Blobs::default())
            .is_err()
    );
    Ok(())
}
