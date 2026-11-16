use exact_toolchain::*;
use flate2::{Compression, GzBuilder};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
};

struct Tree(PathBuf);
impl Tree {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("exact-toolchain-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(path.join("input/bin")).unwrap();
        std::fs::write(path.join("input/bin/exact"), b"prepared executable").unwrap();
        Self(path)
    }
    fn pack(&self) -> Pack {
        Pack {
            directory: self.0.join("input"),
            commit: "a".repeat(40),
            target: "x86_64-unknown-linux-gnu".into(),
            origin: self.0.join("origin"),
        }
    }
    fn fetch(&self, hash: &str, origin: String) -> Fetch {
        Fetch {
            hash: hash.into(),
            origin,
            cache: self.0.join("cache"),
            target: self.pack().target,
        }
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn archive(manifest: &Manifest, names: &[(&str, &[u8], u8)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    let mut entries = vec![("manifest.json", serde_json::to_vec(manifest).unwrap(), b'0')];
    entries.extend(names.iter().map(|(p, b, t)| (*p, b.to_vec(), *t)));
    for (name, bytes, kind) in entries {
        let mut header = tar::Header::new_ustar();
        // Raw path bytes retain the unsafe-path mutation the tar writer would reject.
        header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(tar::EntryType::new(kind));
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, &bytes[..]).unwrap();
    }
    let raw = tar.into_inner().unwrap();
    let mut gzip = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::default());
    gzip.write_all(&raw).unwrap();
    gzip.finish().unwrap()
}
fn manifest() -> Manifest {
    Manifest {
        version: 1,
        commit: "a".repeat(40),
        target: "x86_64-unknown-linux-gnu".into(),
        files: BTreeMap::from([(
            "bin/exact".into(),
            File {
                sha256: digest(b"ok"),
                bytes: 2,
                executable: false,
            },
        )]),
    }
}
fn serve(bytes: Vec<u8>, expected: String) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let started = std::time::Instant::now();
        let mut socket = loop {
            if let Ok((socket, _)) = listener.accept() {
                break socket;
            }
            assert!(
                started.elapsed().as_secs() < 2,
                "bootstrap never fetched the real origin"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let mut request = [0; 4096];
        let n = socket.read(&mut request).unwrap();
        assert!(
            String::from_utf8_lossy(&request[..n]).starts_with(&format!("GET /{expected}.tar.gz "))
        );
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        )
        .unwrap();
        socket.write_all(&bytes).unwrap();
    });
    (url, thread)
}
fn refused(bytes: Vec<u8>, expected: &str) {
    let tree = Tree::new();
    let hash = digest(&bytes);
    let (url, server) = serve(bytes, hash.clone());
    let e = install(&tree.fetch(&hash, url)).unwrap_err();
    server.join().unwrap();
    assert_eq!(e.code, expected, "{e}");
    assert!(!tree.0.join("cache").join(hash).exists());
    assert!(!tree.0.join("escape").exists());
}
#[test]
fn reproducible_pack_and_two_apps_share_one_fetch() {
    let tree = Tree::new();
    let first = pack(&tree.pack()).unwrap();
    let second = pack(&tree.pack()).unwrap();
    assert_eq!(first.hash, second.hash);
    let bytes =
        std::fs::read(tree.0.join("origin").join(format!("{}.tar.gz", first.hash))).unwrap();
    assert_eq!(digest(&bytes), first.hash);
    let (url, server) = serve(bytes, first.hash.clone());
    let first_app = install(&tree.fetch(&first.hash, url.clone())).unwrap();
    server.join().unwrap();
    assert!(first_app.fetched_bytes > 0);
    // The real HTTP origin is stopped: another app with this pin must fetch nothing.
    let second_app = install(&tree.fetch(&first.hash, url)).unwrap();
    assert_eq!(first_app.directory, second_app.directory);
    assert_eq!(second_app.fetched_bytes, 0);
}
#[test]
fn seeded_wrong_hash() {
    let tree = Tree::new();
    let hash = "0".repeat(64);
    let (url, server) = serve(
        archive(&manifest(), &[("bin/exact", b"ok", b'0')]),
        hash.clone(),
    );
    assert_eq!(
        install(&tree.fetch(&hash, url)).unwrap_err().code,
        "toolchain.hash-mismatch"
    );
    server.join().unwrap();
}
#[test]
fn seeded_truncated_archive() {
    let mut bytes = archive(&manifest(), &[("bin/exact", b"ok", b'0')]);
    bytes.truncate(bytes.len() - 5);
    refused(bytes, "toolchain.archive-truncated");
}
#[test]
fn seeded_manifest_file_mismatch() {
    refused(
        archive(&manifest(), &[("bin/exact", b"NO", b'0')]),
        "toolchain.manifest-mismatch",
    );
}
#[test]
fn seeded_escape_and_links() {
    for (path, kind) in [
        ("../escape", b'0'),
        ("/escape", b'0'),
        ("bin/link", b'2'),
        ("bin/hard", b'1'),
    ] {
        refused(
            archive(&manifest(), &[(path, b"ok", kind)]),
            "toolchain.unsafe-path",
        );
    }
}
#[test]
fn seeded_manifest_fields() {
    let good = manifest();
    // Exhaustive destructuring makes a newly added field demand a mutation here.
    let Manifest {
        version,
        commit,
        target,
        files,
    } = good.clone();
    let File {
        sha256,
        bytes,
        executable,
    } = files["bin/exact"].clone();
    let mut seeds = vec![];
    let mut m = good.clone();
    m.version = version + 1;
    seeds.push(m);
    let mut m = good.clone();
    m.commit = format!("{commit}x");
    seeds.push(m);
    let mut m = good.clone();
    m.target = format!("{target}-other");
    seeds.push(m);
    let mut m = good.clone();
    m.files.clear();
    seeds.push(m);
    let mut m = good.clone();
    m.files.get_mut("bin/exact").unwrap().sha256 = format!("{sha256}0");
    seeds.push(m);
    let mut m = good.clone();
    m.files.get_mut("bin/exact").unwrap().bytes = bytes + 1;
    seeds.push(m);
    let mut m = good.clone();
    m.files.get_mut("bin/exact").unwrap().executable = !executable;
    seeds.push(m);
    for m in seeds {
        refused(
            archive(&m, &[("bin/exact", b"ok", b'0')]),
            "toolchain.manifest-mismatch",
        );
    }
    refused(
        archive(&good, &[("bin/exact", b"ok", b'0'), ("extra", b"x", b'0')]),
        "toolchain.manifest-mismatch",
    );
    refused(
        archive(
            &good,
            &[("bin/exact", b"ok", b'0'), ("bin/exact", b"ok", b'0')],
        ),
        "toolchain.manifest-mismatch",
    );
}
#[test]
fn seeded_cache_tamper_is_refused_without_execution() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
    let (url, server) = serve(bytes, p.hash.clone());
    let fetch = tree.fetch(&p.hash, url);
    let installed = install(&fetch).unwrap();
    server.join().unwrap();
    std::fs::write(installed.directory.join("bin/exact"), "changed").unwrap();
    assert_eq!(
        install(&fetch).unwrap_err().code,
        "toolchain.manifest-mismatch"
    );
}

#[test]
fn seeded_pin_shape_and_missing_pin() {
    let tree = Tree::new();
    for value in [
        serde_json::json!({}),
        serde_json::json!({"toolchain": 3}),
        serde_json::json!({"toolchain": "sha256:short"}),
        serde_json::json!({"toolchain": format!("sha256:{}", "A".repeat(64))}),
    ] {
        std::fs::write(tree.0.join("app.json"), value.to_string()).unwrap();
        assert_eq!(pin(&tree.0).unwrap_err().code, "toolchain.pin-invalid");
    }
    let hash = "a".repeat(64);
    std::fs::write(
        tree.0.join("app.json"),
        serde_json::json!({"toolchain":format!("sha256:{hash}")}).to_string(),
    )
    .unwrap();
    assert_eq!(pin(&tree.0).unwrap(), hash);
}

#[test]
fn seeded_pack_link_and_missing_executable() {
    let tree = Tree::new();
    std::os::unix::fs::symlink("/etc/passwd", tree.0.join("input/link")).unwrap();
    assert_eq!(
        pack(&tree.pack()).unwrap_err().code,
        "toolchain.unsafe-path"
    );
    std::fs::remove_file(tree.0.join("input/link")).unwrap();
    std::fs::remove_file(tree.0.join("input/bin/exact")).unwrap();
    assert_eq!(
        pack(&tree.pack()).unwrap_err().code,
        "toolchain.manifest-mismatch"
    );
}
