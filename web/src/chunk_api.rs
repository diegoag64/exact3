//! Explicit chunk-context interface, sibling closure hoisting threshold,
//! per-chunk body-span ratchet, and cross-browser strict CSP builder (LLP 1191 D1.3, D2.3).

/// Raw emitted UTF-8 JS byte threshold above which route arms, `for` bodies,
/// and component mount factories must emit as sibling top-level functions.
pub const HOIST_THRESHOLD_BYTES: usize = 4_096;

/// Maximum ratio of `sum(nested_function_body_spans) / chunk_utf8_bytes`
/// expressed in integer hundredths (`225 / 100 = 2.25`).
pub const MAX_BODY_SPAN_RATIO_PERCENT: usize = 225;

/// Small literal specialization ceiling per deduplicated `(component_id, prop_tuple)`.
pub const MAX_SPECIALIZED_BODY_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkCapabilities {
    pub links_wasm: bool,
    pub links_verified_workers: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionSpan {
    pub nested: bool,
    pub bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkRatchetError {
    UnHoistedNestedClosure {
        bytes: usize,
        limit: usize,
    },
    BodySpanRatioExceeded {
        nested_bytes: usize,
        chunk_bytes: usize,
        limit_percent: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CspError {
    InvalidDigest,
}

/// Checks both structural hoisting invariants on an emitted JS chunk using
/// exact integer arithmetic:
/// 1. Zero nested closures >= 4,096 raw UTF-8 JS bytes.
/// 2. `sum(nested_body_spans) * 100 <= chunk_utf8_bytes * 225`.
pub fn check_chunk_ratchets(
    chunk_utf8_bytes: usize,
    spans: &[FunctionSpan],
) -> Result<usize, ChunkRatchetError> {
    let mut nested_total = 0u128;
    for span in spans {
        if span.nested {
            if span.bytes >= HOIST_THRESHOLD_BYTES {
                return Err(ChunkRatchetError::UnHoistedNestedClosure {
                    bytes: span.bytes,
                    limit: HOIST_THRESHOLD_BYTES,
                });
            }
            nested_total = nested_total.checked_add(span.bytes as u128).ok_or(
                ChunkRatchetError::BodySpanRatioExceeded {
                    nested_bytes: usize::MAX,
                    chunk_bytes: chunk_utf8_bytes,
                    limit_percent: MAX_BODY_SPAN_RATIO_PERCENT,
                },
            )?;
        }
    }
    let denom = (chunk_utf8_bytes.max(1)) as u128;
    let lhs = nested_total.checked_mul(100);
    let rhs = denom.checked_mul(MAX_BODY_SPAN_RATIO_PERCENT as u128);
    let (Some(lhs), Some(rhs)) = (lhs, rhs) else {
        return Err(ChunkRatchetError::BodySpanRatioExceeded {
            nested_bytes: usize::try_from(nested_total).unwrap_or(usize::MAX),
            chunk_bytes: chunk_utf8_bytes,
            limit_percent: MAX_BODY_SPAN_RATIO_PERCENT,
        });
    };
    if lhs > rhs {
        return Err(ChunkRatchetError::BodySpanRatioExceeded {
            nested_bytes: usize::try_from(nested_total).unwrap_or(usize::MAX),
            chunk_bytes: chunk_utf8_bytes,
            limit_percent: MAX_BODY_SPAN_RATIO_PERCENT,
        });
    }
    Ok(usize::try_from(lhs / denom).unwrap_or(usize::MAX))
}

fn is_strict_sha256_base64(s: &str) -> bool {
    let bytes = s.as_bytes();
    // Standard RFC 4648 base64 of a 32-byte SHA-256 digest is always 44 ASCII chars
    // ending with one `=`, and the 43rd sextet carries 4 data bits + 2 zero padding bits.
    if bytes.len() != 44 || bytes[43] != b'=' {
        return false;
    }
    let sextet = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    for &b in &bytes[..42] {
        if sextet(b).is_none() {
            return false;
        }
    }
    sextet(bytes[42]).is_some_and(|v| (v & 0b11) == 0)
}

/// Builds the exact per-document Content-Security-Policy header (LLP 1191 D2.3,
/// LLP 1177.023 §5.6), validating that `boot_sha256_b64` is a strict canonical
/// 32-byte SHA-256 standard base64 digest so directive injection is impossible:
/// - `script-src 'self' 'sha256-<boot>'` (zero `'unsafe-inline'`, zero `'unsafe-eval'`,
///   zero `blob:` in `script-src`; `'wasm-unsafe-eval'` added ONLY when Wasm is linked).
/// - `worker-src blob:` emitted ONLY when pre-verified self-contained workers are linked.
pub fn build_document_csp(
    boot_sha256_b64: &str,
    caps: ChunkCapabilities,
) -> Result<String, CspError> {
    if !is_strict_sha256_base64(boot_sha256_b64) {
        return Err(CspError::InvalidDigest);
    }
    let mut script_src = format!("script-src 'self' 'sha256-{boot_sha256_b64}'");
    if caps.links_wasm {
        script_src.push_str(" 'wasm-unsafe-eval'");
    }
    if caps.links_verified_workers {
        Ok(format!("{script_src}; worker-src blob:"))
    } else {
        Ok(format!("{script_src}; worker-src 'none'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_nested_closure_above_4096_and_body_span_above_225_are_refused() {
        let pct = check_chunk_ratchets(
            10_000,
            &[
                FunctionSpan {
                    nested: false,
                    bytes: 8_000,
                },
                FunctionSpan {
                    nested: true,
                    bytes: 1_500,
                },
            ],
        )
        .unwrap();
        assert!(pct <= MAX_BODY_SPAN_RATIO_PERCENT);

        assert!(matches!(
            check_chunk_ratchets(
                10_000,
                &[FunctionSpan {
                    nested: true,
                    bytes: 4_096
                }]
            ),
            Err(ChunkRatchetError::UnHoistedNestedClosure { bytes: 4_096, .. })
        ));

        assert!(matches!(
            check_chunk_ratchets(
                1_000,
                &[
                    FunctionSpan {
                        nested: true,
                        bytes: 1_200
                    },
                    FunctionSpan {
                        nested: true,
                        bytes: 1_200
                    },
                ]
            ),
            Err(ChunkRatchetError::BodySpanRatioExceeded { .. })
        ));
    }

    #[test]
    fn seeded_csp_forbids_unsafe_eval_blob_and_header_injection() {
        // Canonical base64 of SHA-256("") = 47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=
        let digest = "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
        let plain = build_document_csp(digest, ChunkCapabilities::default()).unwrap();
        assert_eq!(
            plain,
            format!("script-src 'self' 'sha256-{digest}'; worker-src 'none'")
        );
        assert!(!plain.contains("unsafe-eval"));
        assert!(!plain.contains("unsafe-inline"));
        assert!(!plain.contains("blob:"));

        // CSP directive injection, short/non-canonical base64, and URL-safe chars must be refused.
        for bad in [
            "abc' 'unsafe-inline",
            "",
            "=",
            "abc123==",
            // Non-zero padding bits in 43rd char ('V' has bit 0 set vs 'U').
            "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFV=",
            // URL-safe `-` / `_` instead of standard base64 `+` / `/`.
            "47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU=",
        ] {
            assert_eq!(
                build_document_csp(bad, ChunkCapabilities::default()),
                Err(CspError::InvalidDigest),
                "must refuse invalid SHA-256 base64 digest: {bad}"
            );
        }

        let data_app = build_document_csp(
            digest,
            ChunkCapabilities {
                links_wasm: true,
                links_verified_workers: true,
            },
        )
        .unwrap();
        assert_eq!(
            data_app,
            format!("script-src 'self' 'sha256-{digest}' 'wasm-unsafe-eval'; worker-src blob:")
        );
        let script_directive = data_app.split(';').next().unwrap();
        assert!(!script_directive.contains("blob:"));
    }
}
