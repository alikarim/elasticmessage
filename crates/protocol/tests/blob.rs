use em_protocol::*;
/// The sender's word for what the bytes are is not asked for, so it cannot be believed.
#[test]
fn a_blob_reference_is_computed_from_the_bytes() {
    let mut b = Blobs::default();
    let k = b.take_b64("YWJj").unwrap();
    assert_eq!(k, "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "the published hash of `abc`");
    assert_eq!(b.b64(&k).unwrap(), "YWJj"); assert!(blob_ok(&k));
    assert_eq!(read("[100000000000000000001]").unwrap_err().code, "invalid"); assert!(read("[\"100000000000000000001\", 1e300, 100000000000000000000]").is_ok());
}
