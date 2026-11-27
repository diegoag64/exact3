/// The SHA-256 of `normalization.txt` as `extract.py` writes it from the
/// pinned Unicode 18.0.0 inputs. The build refuses any other table.
pub const NORMALIZATION_SHA256: &str =
    "dca3434f5619c8b3556e1632d1046dbb77816b400b7773b2658fb6401ab0a97a";

pub fn verify_normalization(bytes: &[u8]) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest == NORMALIZATION_SHA256 {
        Ok(())
    } else {
        Err(format!(
            "data/normalization.txt has SHA-256 {digest}, not the pinned \
             {NORMALIZATION_SHA256}; regenerate it with data/extract.py from \
             the pinned Unicode inputs"
        ))
    }
}
