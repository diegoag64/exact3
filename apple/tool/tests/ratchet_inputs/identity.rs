use sha2::{Digest, Sha256};

pub fn digest(bytes: &[u8]) -> Result<String, String> {
    let mut bytes = bytes.to_vec();
    let word = |bytes: &[u8], at: usize| -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            bytes
                .get(at..at + 4)
                .ok_or("truncated Mach-O; rebuild the device product")?
                .try_into()
                .unwrap(),
        ))
    };
    if word(&bytes, 0)? != 0xfeedfacf {
        return Err("expected a little-endian 64-bit Mach-O; build a device product".into());
    }
    let commands = word(&bytes, 16)?;
    let end = 32usize
        .checked_add(word(&bytes, 20)? as usize)
        .filter(|end| *end <= bytes.len())
        .ok_or("invalid Mach-O load commands; rebuild the device product")?;
    let (mut at, mut found) = (32usize, false);
    for _ in 0..commands {
        let command = word(&bytes, at)?;
        let size = word(&bytes, at + 4)? as usize;
        if size < 8 || at.checked_add(size).is_none_or(|next| next > end) {
            return Err("invalid Mach-O command; rebuild the device product".into());
        }
        if command == 0x1b {
            if found || size != 24 {
                return Err("expected one LC_UUID; rebuild the device product".into());
            }
            bytes[at + 8..at + 24].fill(0);
            found = true;
        }
        at += size;
    }
    if !found || at != end {
        return Err(
            "expected one LC_UUID and complete commands; rebuild the device product".into(),
        );
    }
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[cfg(target_os = "macos")]
#[test]
fn product_identity_refuses_code_and_constants_and_accepts_uuid_only() {
    use std::{fs, process::Command};
    let out = exact_apple_tool::root().join("target/lane/product-identity-seeds");
    fs::create_dir_all(&out).unwrap();
    let mut products = vec![];
    for (name, code) in [
        ("base", "int main(void) { return 0; }"),
        (
            "function",
            "int added_function(void) { return 7; } int main(void) { return 0; }",
        ),
        (
            "constant",
            "const char added_constant[] = \"extra constant\"; int main(void) { return 0; }",
        ),
    ] {
        let source = out.join(format!("{name}.c"));
        let product = out.join(name);
        fs::write(&source, code).unwrap();
        let compiled = Command::new("xcrun")
            .args([
                "--sdk",
                "iphoneos",
                "clang",
                "-target",
                "arm64-apple-ios16.0",
                "-Oz",
                "-Wl,-no_adhoc_codesign",
            ])
            .arg(&source)
            .arg("-o")
            .arg(&product)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        assert!(Command::new("xcrun")
            .arg("strip")
            .arg(&product)
            .status()
            .unwrap()
            .success());
        products.push(fs::read(product).unwrap());
    }
    let baseline = digest(&products[0]).unwrap();
    for (kind, bytes) in ["function", "constant"].into_iter().zip(&products[1..]) {
        assert_ne!(
            digest(bytes).unwrap(),
            baseline,
            "{kind} seed must be refused"
        );
        eprintln!("product identity refuses added {kind}");
    }
    let mut uuid = products[0].clone();
    let mut at = 32;
    while u32::from_le_bytes(uuid[at..at + 4].try_into().unwrap()) != 0x1b {
        at += u32::from_le_bytes(uuid[at + 4..at + 8].try_into().unwrap()) as usize;
    }
    uuid[at + 8] ^= 1;
    assert_eq!(digest(&uuid).unwrap(), baseline, "UUID alone must pass");
}
