use asset_pack::{compress, decompress};

#[test]
fn round_trips_empty_input() {
    let compressed = compress(b"").expect("compress empty");
    assert_eq!(decompress(&compressed).expect("decompress empty"), b"");
}

#[test]
fn round_trips_ascii_and_unicode_bytes() {
    let original = "Hello, world!\n你好 🌍\r\n".as_bytes();
    let compressed = compress(original).expect("compress");
    assert_eq!(decompress(&compressed).expect("decompress"), original);
}

#[test]
fn compression_is_deterministic_and_contracting() {
    let original = vec![b'x'; 4096];
    let first = compress(&original).expect("compress first");
    let second = compress(&original).expect("compress second");
    assert_eq!(first, second);
    assert!(first.len() < original.len());
}

#[test]
fn rejects_corrupt_compressed_bytes() {
    assert!(decompress(&[0xff, 0xff, 0xff, 0xff]).is_err());
}
