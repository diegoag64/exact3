//! Hostless generation of the browser descriptor and exhaustive reply corpus.
use exact_gpu_device::{encode_replies, reply_examples, reply_schema};
fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    std::fs::write(root.join("reply-schema.mjs"), reply_schema()).unwrap();
    let bytes = encode_replies(&reply_examples());
    let mut text = String::with_capacity(bytes.len() * 2 + 1);
    for byte in bytes {
        use std::fmt::Write;
        write!(text, "{byte:02x}").unwrap();
    }
    text.push('\n');
    std::fs::write(root.join("tests/reply-cases.hex.txt"), text).unwrap();
}
