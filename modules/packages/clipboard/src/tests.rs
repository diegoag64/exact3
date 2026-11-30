use crate::*;

fn make_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32_ieee(&crc_input).to_be_bytes());
    out
}

#[test]
fn html_sanitizer_strips_xss_scripts_events_and_unsafe_urls_while_keeping_safe_markup() {
    schema().validate().unwrap();
    let dirty = r#"<div onclick="alert(1)"><script>steal()</script><p>Hello <a href="https://exact.example/ok" onmouseover="x()">world</a> and <a href="javascript:alert(2)">bad</a></p><iframe src="https://evil.example"></iframe></div>"#;
    let clean = sanitize_html(dirty).unwrap();
    assert!(!clean.contains("script"));
    assert!(!clean.contains("steal"));
    assert!(!clean.contains("onclick"));
    assert!(!clean.contains("onmouseover"));
    assert!(!clean.contains("javascript:"));
    assert!(!clean.contains("iframe"));
    assert!(clean.contains("<a href=\"https://exact.example/ok\">world</a>"));
    assert!(clean.contains("<p>Hello"));
}

#[test]
fn png_sanitizer_preserves_apng_chunks_strips_exif_and_refuses_bad_crc() {
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&make_chunk(b"IHDR", &[0u8; 13]));
    png.extend_from_slice(&make_chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
    png.extend_from_slice(&make_chunk(b"eXIf", b"GPS-SECRET-LOCATION"));
    png.extend_from_slice(&make_chunk(b"IDAT", b"imgdata"));
    png.extend_from_slice(&make_chunk(b"IEND", b""));

    let clean = sanitize_png(&png).unwrap();
    assert!(clean.windows(4).any(|w| w == b"acTL"));
    assert!(!clean.windows(4).any(|w| w == b"eXIf"));
    assert!(!clean.windows(10).any(|w| w == b"GPS-SECRET"));

    // Seeded tamper: corrupt one byte of CRC -> refused!
    let mut bad = png.clone();
    let last = bad.len() - 1;
    bad[last] ^= 0xff;
    assert!(matches!(
        sanitize_png(&bad),
        Err(SanitizeError::BadChunkCrc { .. })
    ));
}

#[test]
fn seeded_temp_file_tracker_removes_files_on_ttl_and_destroy() {
    let f1 = std::env::temp_dir().join(format!("exact-clip-ttl-1-{}", std::process::id()));
    let f2 = std::env::temp_dir().join(format!("exact-clip-ttl-2-{}", std::process::id()));
    std::fs::write(&f1, b"a").unwrap();
    std::fs::write(&f2, b"b").unwrap();

    let mut tracker = ClipboardTempTracker::default();
    tracker.track(f1.clone(), 100);
    tracker.track(f2.clone(), 500);
    assert_eq!(tracker.sweep_expired(200), 1);
    assert!(!f1.exists());
    assert!(f2.exists());
    assert_eq!(tracker.destroy(), 1);
    assert!(!f2.exists());
}
