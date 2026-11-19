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
    /// `create_dir` is exclusive, so a name another test holds is skipped, never shared; a
    /// clock reading is not unique between threads.
    fn new() -> Self {
        let path = (0..)
            .map(|n| {
                std::env::temp_dir().join(format!("exact-toolchain-{}-{n}", std::process::id()))
            })
            .find(|path| match std::fs::create_dir(path) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
                Err(e) => panic!("{}: {e}", path.display()),
            })
            .unwrap();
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
/// Every launch names its app: here a directory beside the cache, which keeps the record.
fn beside(f: &Fetch) -> PathBuf {
    f.cache.with_extension("app")
}
fn install(f: &Fetch) -> Result<Installed> {
    exact_toolchain::install(f, &beside(f))
}
fn verify(f: &Fetch) -> Result<Installed> {
    exact_toolchain::verify(f, &beside(f))
}
impl Drop for Tree {
    /// Cleanup cannot panic: a panic here while a failing test unwinds aborts the process and
    /// hides that test's own failure.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn archive(manifest: &impl serde::Serialize, names: &[(&str, &[u8], u8)]) -> Vec<u8> {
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
        version: 2,
        component: Component::Core,
        parts: BTreeMap::new(),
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
    serve_all(vec![(bytes, expected)])
}
fn serve_all(replies: Vec<(Vec<u8>, String)>) -> (String, std::thread::JoinHandle<()>) {
    serve_delayed(replies, std::time::Duration::ZERO)
}
fn serve_delayed(
    replies: Vec<(Vec<u8>, String)>,
    delay: std::time::Duration,
) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        for (bytes, expected) in replies {
            let started = std::time::Instant::now();
            let mut socket = loop {
                if let Ok((socket, _)) = listener.accept() {
                    // An accepted socket inherits the listener's nonblocking mode on macOS.
                    socket.set_nonblocking(false).unwrap();
                    break socket;
                }
                assert!(
                    started.elapsed().as_secs() < 20,
                    "bootstrap never fetched the real origin"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            let mut request = [0; 4096];
            let n = socket.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..n])
                .starts_with(&format!("GET /{expected}.tar.gz ")));
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            let response = write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .and_then(|()| socket.write_all(&bytes));
            if delay.is_zero() {
                response.unwrap();
            }
        }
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
        component,
        parts,
    } = good.clone();
    let File {
        sha256,
        bytes,
        executable,
    } = files["bin/exact"].clone();
    assert_eq!(component, Component::Core);
    assert!(parts.is_empty());
    let mut seeds = vec![];
    let mut m = good.clone();
    m.component = Component::Javascript;
    seeds.push(m);
    let mut m = good.clone();
    m.parts.insert(
        "unknown".into(),
        Part {
            sha256: "a".repeat(64),
            archive_bytes: 1,
        },
    );
    seeds.push(m);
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

#[test]
fn archive_contains_exactly_one_exact_executable() {
    let tree = Tree::new();
    let good = pack(&tree.pack()).unwrap();
    assert_eq!(
        good.files
            .keys()
            .filter(|p| p.starts_with("bin/exact"))
            .count(),
        1
    );
    for name in ["exact-session", "exact-static-web"] {
        std::fs::write(tree.0.join("input/bin").join(name), b"duplicate engine").unwrap();
        assert_eq!(
            pack(&tree.pack()).unwrap_err().code,
            "toolchain.extra-executable"
        );
        std::fs::remove_file(tree.0.join("input/bin").join(name)).unwrap();
    }
}

#[test]
fn seeded_incomplete_install_has_no_completion_marker() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
    let (url, server) = serve(bytes, p.hash.clone());
    let fetch = tree.fetch(&p.hash, url);
    let installed = install(&fetch).unwrap();
    server.join().unwrap();
    let _ = std::fs::remove_file(installed.directory.join(".complete.json"));
    assert_eq!(
        install(&fetch).unwrap_err().code,
        "toolchain.incomplete-cache"
    );
}

fn javascript(tree: &Tree) -> Packed {
    let root = tree.0.join("javascript/bin");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("bun"), b"javascript runtime").unwrap();
    let mut p = tree.pack();
    p.directory = tree.0.join("javascript");
    pack_component(&p, Component::Javascript, BTreeMap::new()).unwrap()
}
fn core_with_part(p: &Packed) -> Manifest {
    let mut core = manifest();
    core.parts.insert(
        "javascript".into(),
        Part {
            sha256: p.hash.clone(),
            archive_bytes: p.archive_bytes,
        },
    );
    core.parts.insert(
        "browser".into(),
        Part {
            sha256: "b".repeat(64),
            archive_bytes: 1,
        },
    );
    core
}

fn two_parts(tree: &Tree) -> (Manifest, [Packed; 2]) {
    let javascript = javascript(tree);
    let helper = tree.0.join("browser/session/web");
    std::fs::create_dir_all(&helper).unwrap();
    std::fs::write(helper.join("helper.mjs"), "browser driver").unwrap();
    let mut p = tree.pack();
    p.directory = tree.0.join("browser");
    let browser = pack_component(&p, Component::Browser, BTreeMap::new()).unwrap();
    let mut core = core_with_part(&javascript);
    core.parts.insert(
        "browser".into(),
        Part {
            sha256: browser.hash.clone(),
            archive_bytes: browser.archive_bytes,
        },
    );
    (core, [javascript, browser])
}

fn replies(tree: &Tree, parts: &[Packed]) -> Vec<(Vec<u8>, String)> {
    parts
        .iter()
        .map(|p| {
            (
                std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap(),
                p.hash.clone(),
            )
        })
        .collect()
}

#[test]
fn only_a_used_part_is_fetched_from_the_real_origin() {
    let tree = Tree::new();
    let (core, parts) = two_parts(&tree);
    let (url, server) = serve_all(replies(&tree, &parts));
    let fetch = tree.fetch(&"a".repeat(64), url);
    for usage in [Use::Hostless, Use::WebBuild] {
        assert!(install_parts(&fetch, &core, usage, &[], &beside(&fetch))
            .unwrap()
            .is_empty());
        assert!(!fetch.cache.exists());
    }
    let installed = install_parts(
        &fetch,
        &core,
        Use::Browser,
        parts_for(Use::Browser),
        &beside(&fetch),
    )
    .unwrap();
    server.join().unwrap();
    assert_eq!(installed.len(), 2);
    assert!(installed["javascript"].directory.join("bin/bun").is_file());
    assert!(installed["browser"]
        .directory
        .join("session/web/helper.mjs")
        .is_file());
    assert_eq!(
        installed["javascript"].fetched_bytes,
        parts[0].archive_bytes
    );
    assert_eq!(installed["browser"].fetched_bytes, parts[1].archive_bytes);
    assert!(install_parts(
        &fetch,
        &core,
        Use::Browser,
        parts_for(Use::Browser),
        &beside(&fetch)
    )
    .unwrap()
    .values()
    .all(|p| p.fetched_bytes == 0));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_optional_parts_share_the_origin_deadline() {
    const CHILD: &str = "EXACT_PART_DEADLINE_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "seeded_optional_parts_share_the_origin_deadline",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("EXACT_TOOLCHAIN_FETCH_TIMEOUT_MS", "800")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let tree = Tree::new();
    let (core, parts) = two_parts(&tree);
    let (url, server) = serve_delayed(
        replies(&tree, &parts),
        std::time::Duration::from_millis(480),
    );
    let fetch = tree.fetch(&"a".repeat(64), url);
    let result = install_parts(
        &fetch,
        &core,
        Use::Browser,
        parts_for(Use::Browser),
        &beside(&fetch),
    );
    assert!(
        matches!(result, Err(ref e) if e.code == "toolchain.origin-timeout"),
        "optional parts started fresh deadlines: {result:?}"
    );
    assert!(fetch.cache.join(&parts[0].hash).is_dir());
    assert!(!fetch.cache.join(&parts[1].hash).exists());
    server.join().unwrap();
}
#[test]
fn seeded_unused_and_unpinned_parts_are_refused_before_fetch() {
    let tree = Tree::new();
    let p = javascript(&tree);
    let fetch = tree.fetch(&"a".repeat(64), "origin must never be contacted".into());
    let mut core = core_with_part(&p);
    assert_eq!(
        install_parts(
            &fetch,
            &core,
            Use::Hostless,
            &["javascript"],
            &beside(&fetch)
        )
        .unwrap_err()
        .code,
        "toolchain.unused-part"
    );
    assert_eq!(
        install_parts(
            &fetch,
            &core,
            Use::WebBuild,
            &["javascript"],
            &beside(&fetch)
        )
        .unwrap_err()
        .code,
        "toolchain.unused-part"
    );
    core.parts.clear();
    assert_eq!(
        install_parts(
            &fetch,
            &core,
            Use::Browser,
            parts_for(Use::Browser),
            &beside(&fetch)
        )
        .unwrap_err()
        .code,
        "toolchain.unpinned-part"
    );
    assert!(!fetch.cache.exists());
}
#[test]
fn seeded_part_fields_refuse_wrong_hash_and_size() {
    let tree = Tree::new();
    let p = javascript(&tree);
    let Part {
        sha256,
        archive_bytes,
    } = core_with_part(&p).parts["javascript"].clone();
    for (hash, size, expected) in [
        ("0".repeat(64), archive_bytes, "toolchain.hash-mismatch"),
        (sha256, archive_bytes + 1, "toolchain.part-mismatch"),
    ] {
        let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
        let (url, server) = serve(bytes, hash.clone());
        let mut core = core_with_part(&p);
        core.parts.insert(
            "javascript".into(),
            Part {
                sha256: hash,
                archive_bytes: size,
            },
        );
        let f = tree.fetch(&"a".repeat(64), url);
        assert_eq!(
            install_parts(
                &f,
                &core,
                Use::Browser,
                parts_for(Use::Browser),
                &beside(&f)
            )
            .unwrap_err()
            .code,
            expected
        );
        server.join().unwrap();
    }
}

#[test]
fn seeded_same_size_edit_is_refused_by_full_verification() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
    let (url, server) = serve(bytes, p.hash.clone());
    let fetch = tree.fetch(&p.hash, url);
    let installed = install(&fetch).unwrap();
    server.join().unwrap();
    let file = installed.directory.join("bin/exact");
    let old = std::fs::metadata(&file).unwrap().modified().unwrap();
    let n = std::fs::metadata(&file).unwrap().len() as usize;
    std::fs::write(&file, vec![b'x'; n]).unwrap();
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(old))
        .unwrap();
    assert_eq!(
        verify(&fetch).unwrap_err().code,
        "toolchain.manifest-mismatch"
    );
}

#[test]
fn seeded_unlisted_session_executable_is_refused() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
    let (url, server) = serve(bytes, p.hash.clone());
    let fetch = tree.fetch(&p.hash, url);
    let installed = install(&fetch).unwrap();
    server.join().unwrap();
    let alias = installed.directory.join("bin/exact-session");
    assert!(!alias.exists());
    verify(&fetch).unwrap();
    std::fs::write(alias, b"second executable").unwrap();
    assert_eq!(
        install(&fetch).unwrap_err().code,
        "toolchain.manifest-mismatch"
    );
}

#[test]
fn warm_install_trusts_a_complete_entry_without_reading_the_archive() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
    let (url, server) = serve(bytes, p.hash.clone());
    let fetch = tree.fetch(&p.hash, url);
    install(&fetch).unwrap();
    server.join().unwrap();
    std::fs::remove_file(fetch.cache.join(format!("{}.tar.gz", p.hash))).unwrap();
    assert_eq!(install(&fetch).unwrap().fetched_bytes, 0);
}

#[test]
fn warm_install_is_taken_on_its_app_record_and_on_no_other() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let origin = tree.pack().origin;
    let fetch = tree.fetch(&p.hash, origin.to_str().unwrap().into());
    install(&fetch).unwrap();
    std::fs::rename(&origin, origin.with_extension("away")).unwrap();
    // The app that kept the record asks nothing of the origin; another app has no record.
    assert_eq!(install(&fetch).unwrap().fetched_bytes, 0);
    let refused = exact_toolchain::install(&fetch, &tree.0.join("another")).unwrap_err();
    assert_eq!(refused.code, "toolchain.origin-unchecked");
}

#[test]
fn seeded_cache_under_its_origin_is_refused_whatever_entry_it_holds() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let origin = tree.pack().origin;
    let fetch = tree.fetch(&p.hash, origin.to_str().unwrap().into());
    install(&fetch).unwrap();
    // The origin's writer holds a complete entry in a cache under the origin.
    let cache = origin.join("cache");
    std::fs::rename(&fetch.cache, &cache).unwrap();
    let under = Fetch { cache, ..fetch };
    assert_eq!(
        install(&under).unwrap_err().code,
        "toolchain.directory-overlap"
    );
}

#[test]
fn explicit_verification_rehashes_the_archive() {
    let tree = Tree::new();
    let p = pack(&tree.pack()).unwrap();
    let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
    let (url, server) = serve(bytes, p.hash.clone());
    let fetch = tree.fetch(&p.hash, url);
    install(&fetch).unwrap();
    server.join().unwrap();
    verify(&fetch).unwrap();
    std::fs::write(
        fetch.cache.join(format!("{}.tar.gz", p.hash)),
        b"changed archive",
    )
    .unwrap();
    assert_eq!(install(&fetch).unwrap().fetched_bytes, 0);
    assert_eq!(verify(&fetch).unwrap_err().code, "toolchain.hash-mismatch");
}

#[test]
fn hourly_origin_retains_complete_records_and_shared_parts() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pack_test.py");
    assert!(std::process::Command::new("python3")
        .arg(script)
        .status()
        .unwrap()
        .success());
}

#[test]
fn seeded_missing_or_unknown_manifest_fields_are_refused() {
    let mut base = serde_json::to_value(manifest()).unwrap();
    base["parts"] = serde_json::json!({"javascript":{"sha256":"a".repeat(64),"archive_bytes":1}});
    for pointer in ["", "/files/bin~1exact", "/parts/javascript"] {
        let keys: Vec<String> = base
            .pointer(pointer)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        for key in keys {
            let mut seed = base.clone();
            seed.pointer_mut(pointer)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(&key);
            refused(
                archive(&seed, &[("bin/exact", b"ok", b'0')]),
                "toolchain.manifest-mismatch",
            );
        }
        let mut seed = base.clone();
        seed.pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("unknown".into(), serde_json::json!(true));
        refused(
            archive(&seed, &[("bin/exact", b"ok", b'0')]),
            "toolchain.manifest-mismatch",
        );
    }
}

#[test]
#[cfg(unix)]
fn seeded_non_utf8_bootstrap_input_has_a_named_refusal() {
    use std::os::unix::ffi::OsStringExt;
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_exact-bootstrap"))
        .arg(std::ffi::OsString::from_vec(vec![255]))
        .args(["origin", "cache", "--", "version"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("UTF-8"));
}

/// An origin for two installs of one pin. It answers the second request first and holds the
/// first until `release`, so the first installer has passed its "already installed?" check and
/// finds the pin installed by someone else when it publishes.
struct Held {
    url: String,
    first_arrived: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
    server: std::thread::JoinHandle<()>,
}
fn held(bytes: Vec<u8>, expected: String) -> Held {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (arrived, first_arrived) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let request = || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(20)))
                .unwrap();
            let mut request = [0; 4096];
            let n = socket.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..n])
                .starts_with(&format!("GET /{expected}.tar.gz ")));
            socket
        };
        let reply = |mut socket: std::net::TcpStream| {
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            socket.write_all(&bytes).unwrap();
        };
        let first = request();
        arrived.send(()).unwrap();
        reply(request());
        released.recv().unwrap();
        reply(first);
    });
    Held {
        url,
        first_arrived,
        release,
        server,
    }
}
fn packed_runnable(tree: &Tree) -> (Packed, Vec<u8>) {
    use std::os::unix::fs::PermissionsExt;
    let exact = tree.0.join("input/bin/exact");
    std::fs::write(&exact, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&exact, std::fs::Permissions::from_mode(0o755)).unwrap();
    let p = pack(&tree.pack()).unwrap();
    let bytes = std::fs::read(tree.pack().origin.join(format!("{}.tar.gz", p.hash))).unwrap();
    (p, bytes)
}
/// Two installers of one pin both succeed with one complete directory and leave no stage.
fn assert_one_installed(fetch: &Fetch, a: &Installed, b: &Installed) {
    assert_eq!(a.directory, b.directory);
    assert_eq!(install(fetch).unwrap().fetched_bytes, 0);
    let mut entries: Vec<String> = std::fs::read_dir(&fetch.cache)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    entries.sort();
    assert!(entries.is_empty(), "stages left behind: {entries:?}");
}
#[test]
fn two_threads_install_one_pin_at_once() {
    let tree = Tree::new();
    let (p, bytes) = packed_runnable(&tree);
    let origin = held(bytes, p.hash.clone());
    let fetch = tree.fetch(&p.hash, origin.url.clone());
    let first = {
        let fetch = fetch.clone();
        std::thread::spawn(move || install(&fetch))
    };
    origin.first_arrived.recv().unwrap();
    let second = install(&fetch).unwrap();
    origin.release.send(()).unwrap();
    let first = first.join().unwrap().unwrap();
    origin.server.join().unwrap();
    assert!(first.fetched_bytes > 0 && second.fetched_bytes > 0);
    assert_one_installed(&fetch, &first, &second);
}
#[test]
fn two_processes_install_one_pin_at_once() {
    let tree = Tree::new();
    let (p, bytes) = packed_runnable(&tree);
    let origin = held(bytes, p.hash.clone());
    let app = tree.0.join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        format!("{{\"toolchain\":\"sha256:{}\"}}", p.hash),
    )
    .unwrap();
    let fetch = tree.fetch(&p.hash, origin.url.clone());
    let bootstrap = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_exact-bootstrap"))
            .arg(&app)
            .arg(&origin.url)
            .arg(&fetch.cache)
            .args(["--", "version"])
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = bootstrap();
    origin.first_arrived.recv().unwrap();
    let second = bootstrap().wait_with_output().unwrap();
    origin.release.send(()).unwrap();
    let first = first.wait_with_output().unwrap();
    origin.server.join().unwrap();
    for out in [&first, &second] {
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        assert!(stderr.contains("fetched_bytes=") && !stderr.contains("fetched_bytes=0"));
    }
    let directory = fetch.cache.join(&p.hash);
    let installed = Installed {
        directory,
        fetched_bytes: 0,
    };
    assert_one_installed(&fetch, &installed, &installed);
}
/// A live attempt's stage, under the name this process would choose first, is not this
/// attempt's: a second installer in this process takes a fresh name and leaves it alone.
#[test]
fn a_live_stage_of_this_process_is_left_alone() {
    let tree = Tree::new();
    let (p, bytes) = packed_runnable(&tree);
    let fetch = tree.fetch(&p.hash, String::new());
    std::fs::create_dir_all(&fetch.cache).unwrap();
    let live: Vec<_> = [
        format!(".{}-{}", p.hash, std::process::id()),
        format!(".{}.{}.0.stage", p.hash, std::process::id()),
    ]
    .iter()
    .map(|name| fetch.cache.join(name))
    .collect();
    for stage in &live {
        std::fs::create_dir(stage).unwrap();
    }
    let (url, server) = serve(bytes, p.hash.clone());
    let installed = install(&Fetch {
        origin: url,
        ..fetch.clone()
    })
    .unwrap();
    server.join().unwrap();
    assert!(installed.fetched_bytes > 0);
    for stage in &live {
        assert!(stage.is_dir(), "{} was removed", stage.display());
    }
}
/// A crash between staging and publishing leaves a stage; the next fetching install sweeps a
/// stage older than an hour and keeps a younger one, which may still be writing.
#[test]
fn a_crashed_attempts_stage_is_swept_by_age() {
    let tree = Tree::new();
    let (p, bytes) = packed_runnable(&tree);
    let fetch = tree.fetch(&p.hash, String::new());
    let stale = fetch.cache.join(format!(".{}.1.0.stage", "b".repeat(64)));
    let young = fetch.cache.join(format!(".{}.1.0.stage", "c".repeat(64)));
    for stage in [&stale, &young] {
        std::fs::create_dir_all(stage.join("bin")).unwrap();
        std::fs::write(stage.join("bin/exact"), b"half written").unwrap();
    }
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
    std::fs::File::open(&stale)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(old))
        .unwrap();
    let (url, server) = serve(bytes, p.hash.clone());
    install(&Fetch {
        origin: url,
        ..fetch.clone()
    })
    .unwrap();
    server.join().unwrap();
    assert!(!stale.exists(), "a stale stage survived the next install");
    assert!(young.join("bin/exact").is_file());
}
#[test]
fn two_trees_created_at_once_are_distinct() {
    for _ in 0..2 {
        let start = std::sync::Arc::new(std::sync::Barrier::new(16));
        let trees: Vec<Tree> = (0..16)
            .map(|_| {
                let start = start.clone();
                std::thread::spawn(move || {
                    start.wait();
                    Tree::new()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        let names: std::collections::BTreeSet<_> = trees.iter().map(|t| t.0.clone()).collect();
        assert_eq!(names.len(), trees.len(), "two tests would share one tree");
    }
}
