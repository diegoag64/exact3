//! Single-table JNI ABI contract verified against `java/ExactGameActivity.java` (LLP 1183.014 N3).

/// Authoritative native entry-point declarations shared with `ExactGameActivity.java`.
pub const ABI_ENTRIES: &[&str] = &[
    "private static native void nativeVerifyAbi(int abiVersion);",
    "private static native void nativeOnSurfaceCreated(long handle, Surface surface);",
    "private static native void nativeOnSurfaceChanged(long handle, int widthPx, int heightPx, float density);",
    "private static native void nativeOnSurfaceDestroyed(long handle);",
    "private static native void nativeOnLifecycle(long handle, int edge, long bootTimeNs);",
    "private static native void nativeOnFocusChanged(long handle, boolean hasFocus, long monoNs);",
    "private static native void nativeOnInsetsChanged(long handle, int topPx, int rightPx, int bottomPx, int leftPx, float density);",
    "private static native void nativeOnTouchBatch(long handle, MotionEvent event);",
    "private static native void nativeOnKeyEvent(long handle, KeyEvent event);",
    "private static native void nativeOnTrimMemory(long handle, int level);",
    "private static native void nativeOnThermalStatus(long handle, int status);",
];

/// Deterministic 32-bit FNV-1a digest of [`ABI_ENTRIES`].
pub const fn compute_abi_version(entries: &[&str]) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    let mut i = 0;
    while i < entries.len() {
        let bytes = entries[i].as_bytes();
        let mut j = 0;
        while j < bytes.len() {
            hash ^= bytes[j] as u32;
            hash = hash.wrapping_mul(0x0100_0193);
            j += 1;
        }
        hash ^= b'\n' as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    hash
}

/// Pinned ABI digest verified at `ExactGameActivity` class load and by host tests.
pub const ABI_VERSION: u32 = compute_abi_version(ABI_ENTRIES);

/// Verifies that `java_source` declares every exact `native` signature in
/// [`ABI_ENTRIES`] and matches [`ABI_VERSION`] (or flags drift explicitly).
pub fn verify_java_activity_source(java_source: &str) -> Result<(), String> {
    let mut found_native = Vec::new();
    let mut declared_version: Option<u32> = None;

    for raw in java_source.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("public static final int ABI_VERSION = ") {
            let hex = rest
                .trim_end_matches(';')
                .trim()
                .strip_prefix("0x")
                .ok_or("ABI_VERSION must be a 0x-prefixed hex literal")?
                .replace('_', "");
            declared_version = Some(
                u32::from_str_radix(&hex, 16)
                    .map_err(|e| format!("invalid ABI_VERSION hex: {e}"))?,
            );
        }
        if line.contains(" native ") {
            found_native.push(line);
        }
    }

    for &expected in ABI_ENTRIES {
        if !found_native.contains(&expected) {
            return Err(format!(
                "ExactGameActivity.java missing required JNI declaration: {expected}"
            ));
        }
    }
    if found_native.len() != ABI_ENTRIES.len() {
        return Err(format!(
            "ExactGameActivity.java declares {} native methods, table lists {}",
            found_native.len(),
            ABI_ENTRIES.len()
        ));
    }
    match declared_version {
        Some(v) if v == ABI_VERSION => Ok(()),
        Some(v) => Err(format!(
            "ABI_VERSION drift: Java declares 0x{v:08X}, Rust table computes 0x{ABI_VERSION:08X}"
        )),
        None => Err("ExactGameActivity.java does not declare ABI_VERSION".into()),
    }
}
