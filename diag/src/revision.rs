//! A source revision: the SHA-256 of a file's bytes. A fix names the revision
//! it was computed against, and applies only to that content.

use sha2::{Digest, Sha256};

/// `sha256:` and the hex digest of `bytes`.
pub fn revision(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_input_has_the_known_digest() {
        assert_eq!(
            super::revision(b""),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
