#![cfg(all(target_os = "linux", debug_assertions))]

#[allow(dead_code)]
mod common;

use common::*;
use exact_delivery::{ActiveRelease, Blob, Delivery, EmbeddedAssets};
use std::path::Path;
use std::process::Command;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Instant;

#[test]
fn work_subprocess() {
    let Some(path) = std::env::var_os("EXACT_DELIVERY_WORK_DIR") else {
        return;
    };
    let path = Path::new(&path);
    let count: usize = std::env::var("EXACT_DELIVERY_WORK_COUNT")
        .unwrap()
        .parse()
        .unwrap();
    let mut fixture = Fixture::new();
    let mode = std::env::var("EXACT_DELIVERY_WORK_MODE").unwrap();
    if mode == "blob-large-root" {
        fill_root_roles(&mut fixture);
    }
    let mut bootstrap = fixture.bootstrap();
    if mode == "clock-floor" {
        bootstrap.time_floor = NOW;
    }
    let seed = std::env::var("EXACT_DELIVERY_WORK_SEED").unwrap();
    let start = Instant::now();
    let receipt = Arc::new(LazyReceipt {
        count,
        visits: AtomicUsize::new(0),
    });
    if seed == "receipt" {
        assert_eq!(receipt.entries().count(), count);
    }
    fixture.embedded.assets = receipt.clone();
    if let Some(name) = mode.strip_prefix("oversized-") {
        use exact_delivery::Error;

        let signed = fixture.signed(1, &fixture.manifest(&[]));
        let mut store =
            Delivery::open(path, fixture.envelope, fixture.embedded, bootstrap).unwrap();
        let id = exact_delivery::ReleaseId {
            sequence: 1,
            manifest_sha256: exact_trust::sha256_bytes(&signed.manifest),
        };
        if seed == name {
            use std::io::Read;
            std::fs::File::open(path.join(name))
                .unwrap()
                .read_exact(&mut [0])
                .unwrap();
        }
        let result = if name == "manifest.json" {
            store.prune_unreferenced().map(|_| ())
        } else {
            store.missing_blobs(id).map(|_| ())
        };
        if name == "manifest.json" {
            assert!(matches!(result, Err(Error::ManifestLength)));
        } else {
            assert!(
                matches!(result, Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData)
            );
        }
        println!("work_ns={}", start.elapsed().as_nanos());
    } else if mode == "oversized" {
        use exact_delivery::Error;
        use std::io::Read;

        let mut store = Delivery::open(
            path,
            fixture.envelope.clone(),
            fixture.embedded.clone(),
            bootstrap.clone(),
        )
        .unwrap();
        let selection = store.select_launch().unwrap();
        let ActiveRelease::Staged(id) = selection else {
            panic!("expected installed release")
        };
        let signed = fixture.signed(id.sequence, &fixture.manifest(&[]));
        if seed == "oversized" {
            let path = path
                .join("releases")
                .join(exact_trust::sha256_hex(&signed.manifest))
                .join("envelope.json");
            std::fs::File::open(path)
                .unwrap()
                .read_exact(&mut [0])
                .unwrap();
        }
        assert!(matches!(
            store.open_generation(selection),
            Err(Error::ManifestLength)
        ));
        fixture.envelope.embedded_bundle_id = "next binary".into();
        let mut store =
            Delivery::open(path, fixture.envelope, fixture.embedded, bootstrap).unwrap();
        assert!(matches!(
            store.begin_launch(SCHEMA),
            Err(Error::CompatibilityReceipt)
        ));
        println!("work_ns={}", start.elapsed().as_nanos());
    } else if mode.starts_with("blob") {
        let signed = fixture.signed(
            1,
            &fixture.manifest(
                &assets(count)
                    .iter()
                    .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
                    .collect::<Vec<_>>(),
            ),
        );
        let mut store =
            Delivery::open(path, fixture.envelope, fixture.embedded, bootstrap).unwrap();
        let id = exact_delivery::ReleaseId {
            sequence: 1,
            manifest_sha256: exact_trust::sha256_bytes(&signed.manifest),
        };
        let start = Instant::now();
        if seed == "manifest" {
            let release = path
                .join("releases")
                .join(exact_trust::sha256_hex(&signed.manifest));
            assert!(!std::fs::read(release.join("manifest.json"))
                .unwrap()
                .is_empty());
        }
        store.stage_blob(id, blob(&[0]).sha256, &[0][..]).unwrap();
        println!("work_ns={}", start.elapsed().as_nanos());
    } else {
        if seed == "scan" {
            assert!(std::fs::read_dir(path.join("blobs")).unwrap().count() > 0);
        }
        if seed == "record" {
            assert_eq!(std::fs::read(path.join("record.json")).unwrap().len(), 1024);
        }
        if seed == "trust" {
            assert!(!std::fs::read(path.join("trust.json")).unwrap().is_empty());
        }
        let (mut store, launch) = Delivery::open_and_begin_launch(
            path,
            fixture.envelope,
            fixture.embedded,
            bootstrap,
            SCHEMA,
        )
        .unwrap();
        assert_eq!(launch.active == ActiveRelease::Embedded, mode == "embedded");
        if mode == "embedded" {
            let generation = store.open_generation(launch.active).unwrap();
            std::hint::black_box(generation);
        }
        println!("work_ns={}", start.elapsed().as_nanos());
    }
    println!("embedded_visits={}", receipt.visits.load(Ordering::Relaxed));
}

struct LazyReceipt {
    count: usize,
    visits: AtomicUsize,
}

const ASSET_NAMES: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_-";

impl EmbeddedAssets for LazyReceipt {
    fn get(&self, name: &str) -> Option<Blob> {
        self.visits.fetch_add(1, Ordering::Relaxed);
        ASSET_NAMES
            .find(name)
            .filter(|index| name.len() == 1 && *index < self.count)
            .map(|index| blob(&index.to_le_bytes()))
    }

    fn entries(&self) -> Box<dyn Iterator<Item = (&str, Blob)> + '_> {
        Box::new((0..self.count).map(|index| {
            self.visits.fetch_add(1, Ordering::Relaxed);
            (&ASSET_NAMES[index..index + 1], blob(&index.to_le_bytes()))
        }))
    }
}

#[test]
fn launch_and_blob_checkpoint_work_are_independent_of_asset_count() {
    for count in [8, 64] {
        assert_work(count, "");
    }
}

#[test]
#[should_panic(expected = "launch must perform zero directory scans")]
fn seeded_launch_scans_blob_directory() {
    assert_work(8, "scan");
}

#[test]
#[should_panic(expected = "a blob checkpoint must read zero manifest bytes")]
fn seeded_blob_checkpoint_reads_manifest() {
    assert_work(8, "manifest");
}

#[test]
#[should_panic(expected = "launch must visit zero in-memory asset entries")]
fn seeded_launch_walks_the_embedded_receipt() {
    assert_work(8, "receipt");
}
#[test]
#[should_panic(expected = "launch must read the boot record once")]
fn seeded_launch_reads_the_record_twice() {
    assert_work(8, "record");
}

#[test]
fn clock_floor_raise_launches_without_reading_trust() {
    for count in [8, 64] {
        assert_clock_floor_launch(count, "");
    }
}

#[test]
#[should_panic(expected = "launch must read the boot record once")]
fn seeded_clock_floor_launch_reads_trust() {
    assert_clock_floor_launch(8, "trust");
}

fn assert_clock_floor_launch(count: usize, seed: &str) {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    fixture.install(&mut store, 1, &[]);
    fixture.restore_trust_before_an_online_root(&mut store, 2);
    trace(&fixture, count, "clock-floor", seed);
}

#[test]
fn oversized_receipts_are_refused_before_reading_the_body() {
    for mib in [8, 64] {
        assert_oversized(mib, "");
    }
}

#[test]
#[should_panic(expected = "oversized receipts must be rejected before reading the body")]
fn seeded_oversized_receipt_reads_body() {
    assert_oversized(8, "oversized");
}

fn assert_oversized(mib: usize, seed: &str) {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    fixture.install(&mut store, 1, &[]);
    let signed = fixture.signed(1, &fixture.manifest(&[]));
    let release = fixture
        .dir
        .path()
        .join("releases")
        .join(exact_trust::sha256_hex(&signed.manifest));
    for name in ["manifest.json", "envelope.json"] {
        std::fs::OpenOptions::new()
            .write(true)
            .open(release.join(name))
            .unwrap()
            .set_len((mib as u64) << 20)
            .unwrap();
    }
    trace(&fixture, mib, "oversized", seed);
}

#[test]
fn oversized_collection_manifests_and_checkpoints_read_no_body() {
    for mib in [8, 64] {
        for name in ["trust.json", "stage.json", "manifest.json"] {
            assert_oversized_checkpoint(mib, name, "");
        }
    }
}

#[test]
#[should_panic(
    expected = "oversized collection and checkpoint files must be refused before reading"
)]
fn seeded_reads_a_body_before_refusing_an_oversized_checkpoint() {
    assert_oversized_checkpoint(8, "stage.json", "stage.json");
}

fn assert_oversized_checkpoint(mib: usize, name: &str, seed: &str) {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let signed = fixture.signed(1, &fixture.manifest(&[]));
    let id = store.stage_update(signed.input(), SCHEMA).unwrap();
    let length = (mib as u64) << 20;
    let path = if name == "manifest.json" {
        store.activate_at(id, SCHEMA, || Some(NOW)).unwrap();
        let release = fixture
            .dir
            .path()
            .join("releases")
            .join(exact_trust::sha256_hex(&signed.manifest));
        std::fs::write(release.join("pin"), length.to_le_bytes()).unwrap();
        release.join(name)
    } else {
        fixture.dir.path().join(name)
    };
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(length)
        .unwrap();
    trace(&fixture, mib, &format!("oversized-{name}"), seed);
}

fn assets(count: usize) -> Vec<(String, [u8; 1])> {
    (0..count)
        .map(|i| (format!("asset-{i}"), [i as u8]))
        .collect()
}

fn assert_work(count: usize, seed: &str) {
    assert_blob_work(count, seed, false);
}

#[test]
fn blob_checkpoint_reads_large_multikey_trust_once() {
    for count in [8, 64] {
        assert_blob_work(count, "", true);
    }
}

fn fill_root_roles(fixture: &mut Fixture) {
    use exact_trust::{key_id, PublicKeyEntry, MAX_ROLE_KEYS};
    use ring::signature::{Ed25519KeyPair, KeyPair};

    let keys = &mut fixture.root.root.keys;
    for seed in 8..8 + (MAX_ROLE_KEYS as u8 - 1) {
        let key = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let public_key = key.public_key().as_ref().try_into().unwrap();
        keys.push(PublicKeyEntry {
            key_id: key_id(&public_key),
            public_key,
        });
    }
    keys.sort_by(|a, b| a.key_id.cmp(&b.key_id));
    fixture.root.targets.keys.clone_from(keys);
    fixture.root.timestamp.keys.clone_from(keys);
}

fn assert_blob_work(count: usize, seed: &str, large_root: bool) {
    let mut fixture = Fixture::new();
    if large_root {
        fill_root_roles(&mut fixture);
    }
    let mut store = fixture.open();
    let owned = assets(count);
    let assets: Vec<_> = owned
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let signed = fixture.signed(1, &fixture.manifest(&assets));
    let id = store.stage_update(signed.input(), SCHEMA).unwrap();
    for (_, bytes) in &assets[1..] {
        store.stage_blob(id, blob(bytes).sha256, *bytes).unwrap();
    }
    let mode = if large_root {
        assert!(fixture.trust().len() > 8 * 1024);
        "blob-large-root"
    } else {
        "blob"
    };
    trace(&fixture, count, mode, seed);
    assert!(store.missing_blobs(id).unwrap().is_empty());
    assert_eq!(std::fs::read(fixture.blob_path(&[0])).unwrap(), [0]);

    if !large_root {
        trace(&fixture, count, "embedded", seed);
        store.activate_at(id, SCHEMA, || Some(NOW)).unwrap();
        trace(&fixture, count, "installed", seed);
    } else {
        store.activate_at(id, SCHEMA, || Some(NOW)).unwrap();
    }
}

fn trace(fixture: &Fixture, count: usize, mode: &str, seed: &str) {
    let output = Command::new("strace")
        .args([
            "-f",
            "-qq",
            "-yy",
            "-s",
            "0",
            "-e",
            "trace=read,pread64,readv,preadv,preadv2,write,pwrite64,writev,getdents,getdents64",
        ])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "work_subprocess", "--nocapture"])
        .env("EXACT_DELIVERY_WORK_DIR", fixture.dir.path())
        .env("EXACT_DELIVERY_WORK_COUNT", count.to_string())
        .env("EXACT_DELIVERY_WORK_MODE", mode)
        .env("EXACT_DELIVERY_WORK_SEED", seed)
        .output()
        .unwrap();
    let trace = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}\n{trace}");
    let root = fixture.dir.path().canonicalize().unwrap();
    let prefix = format!("<{}/", root.display());
    let accesses: Vec<_> = trace
        .lines()
        .filter(|line| line.contains(&prefix))
        .collect();
    let reads: Vec<_> = accesses
        .iter()
        .copied()
        .filter(|line| line.contains("read"))
        .collect();
    let writes: Vec<_> = accesses
        .iter()
        .copied()
        .filter(|line| line.contains("write"))
        .collect();
    let manifest = reads
        .iter()
        .filter(|line| line.contains("/manifest.json>"))
        .count();
    let record_reads = reads
        .iter()
        .filter(|line| line.contains("/record.json>"))
        .count();
    let scans = trace
        .lines()
        .filter(|line| line.contains("getdents") && line.contains(root.to_str().unwrap()))
        .count();
    let blob_reads = reads
        .iter()
        .filter(|line| line.contains("/blobs/") || line.contains("/embedded/"))
        .count();
    let bytes = |calls: &[&str]| -> usize {
        calls
            .iter()
            .map(|line| line.rsplit_once(" = ").unwrap().1.parse::<usize>().unwrap())
            .sum()
    };
    let timing = stdout
        .lines()
        .find(|line| line.starts_with("work_ns="))
        .unwrap();
    let visits = stdout
        .lines()
        .find_map(|line| line.strip_prefix("embedded_visits="))
        .unwrap()
        .parse::<usize>()
        .unwrap();
    println!(
        "N={count}, mode={mode}, reads={}, read_bytes={}, record_reads={record_reads}, manifest_reads={manifest}, scans={scans}, asset_reads={blob_reads}, embedded_visits={visits}, writes={}, write_bytes={}, {timing}",
        reads.len(), bytes(&reads), writes.len(), bytes(&writes),
    );
    if let Some(name) = mode.strip_prefix("oversized-") {
        let suffix = format!("/{name}>");
        assert!(
            reads.iter().all(|line| !line.contains(&suffix)),
            "oversized collection and checkpoint files must be refused before reading"
        );
    } else if mode == "oversized" {
        let envelopes = reads
            .iter()
            .filter(|line| line.contains("/envelope.json>"))
            .count();
        assert_eq!(
            manifest + envelopes,
            0,
            "oversized receipts must be rejected before reading the body"
        );
    } else if mode.starts_with("blob") {
        assert_eq!(
            manifest, 0,
            "a blob checkpoint must read zero manifest bytes"
        );
        assert!(
            reads.len() <= 12 && bytes(&reads) <= 16_384,
            "one blob checkpoint must have bounded reads"
        );
        for name in ["trust.json", "stage.json"] {
            let suffix = format!("/{name}>");
            let checkpoint: Vec<_> = reads
                .iter()
                .copied()
                .filter(|line| line.contains(&suffix))
                .collect();
            assert_eq!(
                (checkpoint.len(), bytes(&checkpoint)),
                (1, 384),
                "one blob checkpoint must have bounded reads from {name}"
            );
        }
        assert_eq!(
            (writes.len(), bytes(&writes)),
            (1, 1),
            "only blob bytes may be written"
        );
    } else {
        assert_eq!(visits, 0, "launch must visit zero in-memory asset entries");
        assert_eq!(scans, 0, "launch must perform zero directory scans");
        assert_eq!(
            blob_reads + manifest,
            0,
            "launch must read zero asset or manifest bytes"
        );
        assert_eq!(
            (reads.len(), record_reads, bytes(&reads)),
            (1, 1, 1024),
            "launch must read the boot record once"
        );
        // A raised clock floor adds one boot record write before the launch attempt.
        let expected = match mode {
            "installed" => 1,
            "clock-floor" => 2,
            _ => 0,
        };
        assert_eq!((writes.len(), bytes(&writes)), (expected, 1024 * expected));
    }
}
