use super::*;

#[test]
fn nonregular_blob_and_envelope_refuse_without_blocking() {
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    let flag = "EXACT_DELIVERY_FIFO_CHILD";
    let fifo = |path: &std::path::Path| {
        assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
    };
    if std::env::var_os(flag).is_some() {
        let fixture = Fixture::new();
        let mut store = fixture.open();
        let signed = fixture.signed(1, &fixture.manifest(&[("plan", b"good")]));
        let id = store.stage_update(signed.input(), SCHEMA).unwrap();
        let path = fixture.blob_path(b"good");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        fifo(&path);
        assert!(matches!(
            store.stage_blob(id, blob(b"good").sha256, &b"good"[..]),
            Err(Error::Io(_))
        ));
        std::fs::remove_file(&path).unwrap();
        let other = fixture.dir.path().join("other-blob");
        std::fs::write(&other, b"good").unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert!(
            matches!(
                store.stage_blob(id, blob(b"good").sha256, &b"good"[..]),
                Err(Error::Io(_))
            ),
            "blob staging must refuse a symlink even when its bytes match"
        );
        std::fs::remove_file(&path).unwrap();
        store
            .stage_blob(id, blob(b"good").sha256, &b"good"[..])
            .unwrap();
        store.activate_at(id, SCHEMA, || Some(NOW)).unwrap();
        drop(store);

        let path = fixture
            .dir
            .path()
            .join("releases")
            .join(exact_trust::sha256_hex(&signed.manifest))
            .join("envelope.json");
        std::fs::remove_file(&path).unwrap();
        fifo(&path);
        let mut fixture = fixture;
        fixture.envelope.runtime_abi += 1;
        assert!(matches!(
            fixture.open().begin_launch(SCHEMA),
            Err(Error::Io(_))
        ));
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "fifo::nonregular_blob_and_envelope_refuse_without_blocking",
        ])
        .env(flag, "1")
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if start.elapsed() >= Duration::from_secs(8) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("a FIFO must be refused without blocking the writer");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
