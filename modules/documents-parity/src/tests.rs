use super::*;
use std::io::Cursor;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_manifest(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "exact3-docs-{tag}-{}-{nanos}/kept.json",
        std::process::id()
    ))
}

/// Deterministic constant-memory generator producing >64 MiB without allocating 64 MiB in RAM.
struct SyntheticLargeReader {
    remaining: usize,
}

impl Read for SyntheticLargeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.remaining.min(buf.len());
        buf[..n].fill(b'A');
        self.remaining -= n;
        Ok(n)
    }
}

#[test]
fn windows_ntfs_and_android_saf_kept_documents_survive_relaunch_and_stream_over_64mib() {
    let manifest = temp_manifest("relaunch");
    {
        let mut store = CrossPlatformKeptStore::open(&manifest).unwrap();
        let win_doc = store
            .keep(
                "report.pdf",
                true,
                KeptDocumentIdentity::WindowsNtfs {
                    volume_serial: 0xABCD_1234,
                    file_index: 98_765_432,
                },
            )
            .unwrap();
        assert_eq!(win_doc, "doc:/1/report.pdf");

        let saf_doc = store
            .keep(
                "notes.txt",
                true,
                KeptDocumentIdentity::AndroidSaf {
                    persistable_uri:
                        "content://com.android.externalstorage.documents/document/primary%3Anotes.txt"
                            .into(),
                    is_tree: false,
                },
            )
            .unwrap();
        assert_eq!(saf_doc, "doc:/2/notes.txt");
    }

    // Reopen after relaunch: both Windows NTFS and Android SAF entries survive intact.
    let reopened = CrossPlatformKeptStore::open(&manifest).unwrap();
    assert_eq!(reopened.len(), 2);
    assert!(matches!(
        reopened.get(1).unwrap().identity,
        KeptDocumentIdentity::WindowsNtfs {
            volume_serial: 0xABCD_1234,
            file_index: 98_765_432
        }
    ));
    assert!(matches!(
        reopened.get(2).unwrap().identity,
        KeptDocumentIdentity::AndroidSaf { is_tree: false, .. }
    ));

    // Stream a 70 MiB file (>64 MiB exact2 cap) through a tiny 16 KiB buffer with O(1) memory.
    let payload_size = 70 * 1024 * 1024;
    let mut form = StreamingMultipartReader::new(
        "exact-boundary-70m",
        vec![
            MultipartPart::Text {
                name: "kind".into(),
                value: "archive".into(),
            },
            MultipartPart::Stream {
                name: "file".into(),
                filename: "big.bin".into(),
                content_type: "application/octet-stream".into(),
                reader: Box::new(SyntheticLargeReader {
                    remaining: payload_size,
                }),
            },
        ],
    )
    .unwrap();
    let mut chunk = [0u8; 16 * 1024];
    let mut total = 0usize;
    loop {
        let n = form.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        total += n;
    }
    assert!(total > payload_size);

    // Small end-to-end framing check.
    let mut small = StreamingMultipartReader::new(
        "bnd",
        vec![MultipartPart::Stream {
            name: "f".into(),
            filename: "a.txt".into(),
            content_type: "text/plain".into(),
            reader: Box::new(Cursor::new(b"hello".to_vec())),
        }],
    )
    .unwrap();
    let mut text = String::new();
    small.read_to_string(&mut text).unwrap();
    assert!(text.contains("--bnd\r\n"));
    assert!(text.contains("hello\r\n--bnd--\r\n"));

    let _ = fs::remove_dir_all(manifest.parent().unwrap());
}

#[test]
fn seeded_refuses_non_saf_uris_and_corrupted_kept_manifest() {
    assert!(matches!(
        validate_android_saf_uri("content://com.android.contacts/contacts/1"),
        Err(DocumentsError::InvalidSafUri(_))
    ));
    assert!(matches!(
        validate_android_saf_uri("file:///etc/passwd"),
        Err(DocumentsError::InvalidSafUri(_))
    ));

    let manifest = temp_manifest("corrupt");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(
        &manifest,
        br#"{"version":1,"next_number":2,"entries":[],"sha256":"0000"}"#,
    )
    .unwrap();
    assert!(CrossPlatformKeptStore::open(&manifest).is_err());

    let _ = fs::remove_dir_all(manifest.parent().unwrap());
}
