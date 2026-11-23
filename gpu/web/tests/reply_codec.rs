#![cfg(not(target_arch = "wasm32"))]
use exact_gpu_device::*;

#[test]
fn replies_roundtrip_and_refuse_corruption() {
    let replies = reply_examples();
    let bytes = encode_replies(&replies);
    if let Some(directory) = std::env::var_os("GPU_WEB_RECORD") {
        let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        std::fs::write(
            std::path::PathBuf::from(directory).join("reply-cases.hex.txt"),
            text,
        )
        .unwrap();
    }
    assert_eq!(decode_replies(&bytes).unwrap(), replies);
    for end in 0..bytes.len() {
        assert!(decode_replies(&bytes[..end]).is_err(), "truncated {end}");
    }
    for i in 0..bytes.len() {
        let mut bad = bytes.clone();
        bad[i] ^= 1;
        assert!(decode_replies(&bad).is_err(), "corrupt {i}");
    }
}
