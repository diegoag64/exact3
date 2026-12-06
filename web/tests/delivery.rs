use exact_static_web::{build, check, Build};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DOMAIN: &str = "app.exact.web";
const CHANNEL: &str = "prod";
const TARGET: &str = "web-static";

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

struct Keys {
    root: Ed25519KeyPair,
    targets: Ed25519KeyPair,
    timestamp: Ed25519KeyPair,
}

impl Keys {
    fn generate() -> Self {
        let mk = |seed: u8| Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        Self {
            root: mk(51),
            targets: mk(52),
            timestamp: mk(53),
        }
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key_id(pair: &Ed25519KeyPair) -> String {
    hex_bytes(&sha256(pair.public_key().as_ref()))
}

fn sign_envelope(payload: &str, signer: &Ed25519KeyPair) -> String {
    let sig = signer.sign(payload.as_bytes());
    format!(
        "{payload}\n---\nsig {} {}\n",
        key_id(signer),
        hex_bytes(sig.as_ref())
    )
}

/// Keeps the 64-hex `key_id` intact and flips one hex nibble inside the 128-hex signature.
fn flip_signature_nibble(envelope: &str) -> String {
    let (payload, sig_block) = envelope.split_once("\n---\n").unwrap();
    let mut parts = sig_block.trim().split(' ');
    let tag = parts.next().unwrap();
    let kid = parts.next().unwrap();
    let sig_hex = parts.next().unwrap();
    assert_eq!(tag, "sig");
    assert_eq!(kid.len(), 64);
    assert_eq!(sig_hex.len(), 128);
    let flipped = if sig_hex.starts_with('0') { '1' } else { '0' };
    format!("{payload}\n---\nsig {kid} {flipped}{}\n", &sig_hex[1..])
}

fn build_root(keys: &Keys, version: u64, issued_at: u64) -> String {
    let rk = format!(
        "{} {}",
        key_id(&keys.root),
        hex_bytes(keys.root.public_key().as_ref())
    );
    let tk = format!(
        "{} {}",
        key_id(&keys.targets),
        hex_bytes(keys.targets.public_key().as_ref())
    );
    let ts = format!(
        "{} {}",
        key_id(&keys.timestamp),
        hex_bytes(keys.timestamp.public_key().as_ref())
    );
    let body = format!(
        "exact-trust-v1:root\n\
         domain {DOMAIN}\n\
         channel {CHANNEL}\n\
         version {version}\n\
         issued_at {issued_at}\n\
         expires_at {}\n\
         freshness automated:86400\n\
         max_targets_validity 86400\n\
         root_threshold 1\n\
         root_keys 1\n\
         {rk}\n\
         targets_threshold 1\n\
         targets_keys 1\n\
         {tk}\n\
         timestamp_threshold 1\n\
         timestamp_keys 1\n\
         {ts}",
        issued_at + 86_400 * 90
    );
    sign_envelope(&body, &keys.root)
}

fn build_timestamp(keys: &Keys, sequence: u64, issued_at: u64, targets: &str) -> String {
    let targets_sha = hex_bytes(&sha256(targets.as_bytes()));
    let body = format!(
        "exact-trust-v1:timestamp\n\
         domain {DOMAIN}\n\
         channel {CHANNEL}\n\
         timestamp_seq {sequence}\n\
         issued_at {issued_at}\n\
         expires_at {}\n\
         targets_sequence {sequence}\n\
         targets_sha256 {targets_sha}",
        issued_at + 3_600
    );
    sign_envelope(&body, &keys.timestamp)
}

fn build_signed_bundle(
    keys: &Keys,
    sequence: u64,
    issued_at: u64,
    payload: &[u8],
) -> serde_json::Value {
    let digest = sha256(payload);
    let digest_hex = hex_bytes(&digest);
    let manifest = serde_json::json!({
        "target": TARGET,
        "runtime_abi": 1,
        "plan_format": 1,
        "grants": [],
        "linked_capabilities": [],
        "schema": { "min_read": 1, "max_read": 2, "writes": 1 },
        "assets": {
            "app.html": { "sha256": digest_hex, "bytes": payload.len() }
        }
    });
    let manifest_text = serde_json::to_string(&manifest).unwrap();
    let manifest_sha = hex_bytes(&sha256(manifest_text.as_bytes()));
    let targets_body = format!(
        "exact-trust-v1:targets\n\
         domain {DOMAIN}\n\
         channel {CHANNEL}\n\
         sequence {sequence}\n\
         issued_at {issued_at}\n\
         expires_at {}\n\
         target {TARGET}\n\
         commit {:040x}\n\
         manifest_sha256 {manifest_sha}\n\
         manifest_bytes {}",
        issued_at + 3_600,
        sequence,
        manifest_text.len()
    );
    let targets = sign_envelope(&targets_body, &keys.targets);
    let timestamp = build_timestamp(keys, sequence, issued_at, &targets);
    let mut blobs = BTreeMap::new();
    blobs.insert(digest_hex, payload.to_vec());
    serde_json::json!({
        "root_chain": [],
        "timestamp": timestamp,
        "targets": targets,
        "manifest": manifest_text,
        "blobs": blobs,
    })
}

fn root_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

#[test]
fn hello_without_delivery_config_emits_zero_delivery_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("hello-site");
    let env = build(&Build {
        app: root_dir().join("apps/hello"),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(env.exit_code, 0, "hello build failed: {}", env.text);
    assert!(!out.join("delivery.json").exists());
    assert!(!out.join("delivery.js").exists());
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(!html.contains("delivery.js"));
    assert!(!html.contains("data-exact-delivery"));
}

#[test]
fn opt_in_web_delivery_integrates_into_prepare_and_passes_webcrypto_rollback_suite() {
    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate();
    let base_now = current_unix_secs() - 120;
    let root_text = build_root(&keys, 1, base_now);

    // 1. Opt into web delivery on notes (which emits nested routes/0.html + index.html + 404.html).
    let app_dir = tmp.path().join("app");
    fs::create_dir_all(&app_dir).unwrap();
    for entry in fs::read_dir(root_dir().join("apps/notes")).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), app_dir.join(entry.file_name())).unwrap();
        }
    }

    let plain_out = tmp.path().join("plain-site");
    let plain_env = build(&Build {
        app: app_dir.clone(),
        out: plain_out,
        development: false,
        fragment: None,
    });
    assert_eq!(
        plain_env.exit_code, 0,
        "plain build failed: {}",
        plain_env.text
    );
    let plain_hash = plain_env.receipt.input["inputs_sha256"]
        .as_str()
        .unwrap()
        .to_string();

    let bootstrap = serde_json::json!({
        "domain": DOMAIN,
        "channel": CHANNEL,
        "origin": "http://127.0.0.1:1/update.json",
        "root_version": 1,
        "root_text": root_text,
        "targets_seq_floor": 0,
        "time_floor": base_now,
        "target": TARGET,
        "runtime_abi": 1,
        "plan_format": 1,
        "schema_version": 1,
    });
    fs::write(
        app_dir.join("delivery.json"),
        serde_json::to_vec(&bootstrap).unwrap(),
    )
    .unwrap();

    // Fragment builds must skip delivery attachment completely.
    let frag_out = tmp.path().join("frag-site");
    let frag_env = build(&Build {
        app: app_dir.clone(),
        out: frag_out.clone(),
        development: false,
        fragment: Some("mount".into()),
    });
    assert_eq!(
        frag_env.exit_code, 0,
        "fragment build failed: {}",
        frag_env.text
    );
    assert!(!frag_out.join("delivery.json").exists());
    assert!(!frag_out.join("delivery.js").exists());

    let out = tmp.path().join("site");
    let env = build(&Build {
        app: app_dir.clone(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env.exit_code, 0,
        "opt-in delivery build failed: {}",
        env.text
    );
    assert_ne!(
        env.receipt.input["inputs_sha256"].as_str().unwrap(),
        plain_hash,
        "delivery.json must contribute to inputs_sha256"
    );
    assert!(out.join("delivery.json").is_file());
    assert!(out.join("delivery.js").is_file());
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains(r#"src="./delivery.js" data-exact-delivery="./delivery.json""#));
    // Nested route HTML must use depth-appropriate relative paths (`../delivery.js`).
    let nested = fs::read_to_string(out.join("routes/1.html")).unwrap();
    assert!(
        nested.contains(r#"src="../delivery.js" data-exact-delivery="../delivery.json""#),
        "nested route missing ../delivery.js tag"
    );

    // 2. Forged root self-signature in delivery.json must fail BOTH `check()` AND `build()`!
    let bad_app = tmp.path().join("bad-app");
    fs::create_dir_all(&bad_app).unwrap();
    for name in ["app.json", "app.contract"] {
        let src = root_dir().join("apps/hello").join(name);
        if src.is_file() {
            fs::copy(&src, bad_app.join(name)).unwrap();
        }
    }
    let mut forged_boot = bootstrap.clone();
    forged_boot["root_text"] = serde_json::json!(flip_signature_nibble(&root_text));
    fs::write(
        bad_app.join("delivery.json"),
        serde_json::to_vec(&forged_boot).unwrap(),
    )
    .unwrap();
    let check_diags = check(&Build {
        app: bad_app.clone(),
        out: tmp.path().join("bad-check"),
        development: false,
        fragment: None,
    });
    assert!(
        !check_diags.is_empty(),
        "exact_static_web::check() must catch forged delivery.json root signature"
    );
    let bad_env = build(&Build {
        app: bad_app,
        out: tmp.path().join("bad-site"),
        development: false,
        fragment: None,
    });
    assert_ne!(
        bad_env.exit_code, 0,
        "forged delivery.json root must refuse build"
    );

    // 3. Spin up a non-blocking loopback HTTP server and run web/tests/delivery.test.mjs in bun.
    let v2 = build_signed_bundle(&keys, 2, base_now + 20, b"<h1>web-v2</h1>");
    let v3 = build_signed_bundle(&keys, 3, base_now + 40, b"<h1>web-v3-stale</h1>");
    let v5 = build_signed_bundle(&keys, 5, base_now + 70, b"<h1>web-v5-bad</h1>");
    let downgrade = build_signed_bundle(&keys, 1, base_now + 50, b"<h1>old</h1>");

    // Genuine Ed25519 signature nibble flip (key_id intact, matching timestamp recomputed).
    let raw_forged = build_signed_bundle(&keys, 2, base_now + 15, b"<h1>forged</h1>");
    let forged_targets = flip_signature_nibble(raw_forged["targets"].as_str().unwrap());
    let mut forged = raw_forged.clone();
    forged["targets"] = serde_json::json!(forged_targets);
    forged["timestamp"] =
        serde_json::json!(build_timestamp(&keys, 2, base_now + 15, &forged_targets));

    // Sequence 4 authenticates trust floor 4 then fails blob verification -> sequence 3 must then be REFUSED!
    let mut bad_blob = build_signed_bundle(&keys, 4, base_now + 60, b"<h1>v4</h1>");
    if let Some(obj) = bad_blob["blobs"].as_object_mut() {
        for (_, v) in obj.iter_mut() {
            *v = serde_json::json!(b"<h1>tampered</h1>".to_vec());
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let v2_bytes = serde_json::to_vec(&v2).unwrap();
    let v5_bytes = serde_json::to_vec(&v5).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let server = thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut req = [0u8; 1024];
                    let n = stream.read(&mut req).unwrap_or(0);
                    let line = std::str::from_utf8(&req[..n]).unwrap_or("");
                    let body = if line.contains("GET /v5.json") {
                        &v5_bytes
                    } else {
                        &v2_bytes
                    };
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(body);
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let vectors_path = tmp.path().join("vectors.json");
    let vectors = serde_json::json!({
        "modulePath": out.join("delivery.js"),
        "bootstrap": bootstrap,
        "nowSec": base_now + 100,
        "v2Url": format!("http://{addr}/v2.json"),
        "v5Url": format!("http://{addr}/v5.json"),
        "v3Stale": v3,
        "forged": forged,
        "downgrade": downgrade,
        "badBlob": bad_blob,
    });
    fs::write(&vectors_path, serde_json::to_vec(&vectors).unwrap()).unwrap();

    let status = Command::new("bun")
        .args(["test", "web/tests/delivery.test.mjs"])
        .current_dir(root_dir())
        .env("EXACT_WEB_DELIVERY_VECTORS", &vectors_path)
        .output()
        .expect("bun test runs");

    // Shut down server BEFORE asserting / joining so failures can never hang in accept().
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();

    assert!(
        status.status.success(),
        "bun web delivery suite failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&status.stdout),
        String::from_utf8_lossy(&status.stderr)
    );
}

/// Each seed mutates one behaviour of `delivery.js`; the bun test it names must fail.
const SEEDS: &[(&str, &[(&str, &str)], &str)] = &[
    (
        "ambiguous storage key",
        &[
            ("return `exact.delivery.v2:${JSON.stringify([domain, channel])}`;", "return `exact.delivery.v2:${domain}:${channel}`;"),
        ],
        "storage key encodes",
    ),
    (
        "equal-sequence unpinned floor accepted",
        &[
            ("if (initialized && seq === st.targetsSeqFloor && st.targetsSha256 !== targetsSha) {", "if (initialized && seq === st.targetsSeqFloor && st.targetsSha256 && st.targetsSha256 !== targetsSha) {"),
        ],
        "equal targets sequence",
    ),
    (
        "targets commit optional",
        &[
            ("    field(key) {\n      if (i >= lines.length)", "    field(key) {\n      if (key === 'commit' && !lines[i]?.startsWith('commit ')) return 'c';\n      if (i >= lines.length)"),
        ],
        "fixed order",
    ),
    (
        "old tab: no pending clear, no epoch check",
        &[
            ("  st.activationEpoch += 1;\n  st.pending = null;\n", "  st.activationEpoch += 1;\n"),
            ("    if (p.activationEpoch !== currentLaunch.activationEpoch) return null;\n    if (st.activationEpoch !== currentLaunch.activationEpoch) return null;\n", ""),
        ],
        "old tab",
    ),
    (
        "cached blob trusted by presence",
        &[
            ("if (await storedBlobIntact(st.blobs[digestHex], digestHex, bytesLen)) continue;", "if (st.blobs[digestHex] !== undefined) continue;"),
        ],
        "cached blob",
    ),
    (
        "no expiry re-check at activation",
        &[
            ("        checkClock(activateNow, current.timeFloor, root.issuedAt, root.expiresAt, 'root');\n        checkClock(activateNow, current.timeFloor, targets.issuedAt, targets.expiresAt, 'targets');\n        if (ts) checkClock(activateNow, current.timeFloor, ts.issuedAt, ts.expiresAt, 'timestamp');\n", ""),
        ],
        "re-checks every signed expiry",
    ),
    (
        "no root snapshot at activation",
        &[
            ("        checkTrustSnapshot(current, root, rootText);\n        if (ts && (", "        if (ts && ("),
        ],
        "rotated away",
    ),
    (
        "markCleanExit closes crashed attempt",
        &[
            ("        if (p.stage !== 'post_first_pixel' || p.crashed) return false;\n        p.stage = 'closed';", "        p.stage = 'closed';"),
        ],
        "page hidden",
    ),
    (
        "collection ignores live-tab pins",
        &[
            ("    keepReleases.add(pin.manifest_sha256);\n", ""),
        ],
        "blob collection",
    ),
    (
        "upgrade resets timestamp floor",
        &[
            ("      st.rootText = bootstrap.root_text;\n      st.timestampFloorKeys", "      st.rootText = bootstrap.root_text;\n      st.timestampSeqFloor = 0;\n      st.timestampSha256 = null;\n      st.timestampFloorKeys"),
        ],
        "timestamp floor resets",
    ),
    (
        "migration without recovery",
        &[
            ("    const current = st.persistedSchema;\n    checkCandidateSchema(bootstrap, schema, current);\n", "    if (st.active) return st.stable ? st.active : st.fallback;\n    const current = st.persistedSchema;\n    checkCandidateSchema(bootstrap, schema, current);\n"),
        ],
        "schema migration",
    ),
    (
        "short blob body accepted",
        &[
            ("  if (exact && total !== maxBytes) throw new Error('delivery response shorter than the signed length');\n", ""),
        ],
        "one buffer of its signed length",
    ),
    (
        "page boot arms staged attempt",
        &[
            ("const launched = await client.launch({ renders: false });", "const launched = await client.launch();"),
        ],
        "page boot runs its embedded build",
    ),
    (
        "one digest two lengths accepted",
        &[
            ("    if (lengths.has(digest) && lengths.get(digest) !== blob.bytes) {", "    if (false) {"),
        ],
        "two lengths",
    ),
    (
        "writers not serialized",
        &[
            ("const locked = (fn) => lock(stateLock, fn);", "const locked = (fn) => fn();"),
        ],
        "cannot overwrite the root",
    ),
    (
        "recovery trusted by presence",
        &[
            ("if (!(await storedBlobIntact(st.blobs[digest], digest, blob.bytes))) return false;", "if (st.blobs[digest] === undefined) return false;"),
        ],
        "verified by digest and length",
    ),
    (
        "wire length trusted under content encoding",
        &[
            ("const lenHeader = wireKnown ? resp.headers?.get('content-length') : null;", "const lenHeader = resp.headers?.get('content-length');"),
        ],
        "content-encoded body",
    ),
    (
        "cross-origin wire length trusted",
        &[
            ("(encoding === '' && resp.type !== 'cors')", "encoding === ''"),
        ],
        "cross-origin body",
    ),
    (
        "clock read before recovery verification",
        &[
            ("        await collect(current);\n        const activateNow = nowSec();\n", "        await collect(current);\n"),
            ("        const result = { sequence: seq, manifest_sha256: manifestSha };\n", "        const activateNow = nowSec();\n        const result = { sequence: seq, manifest_sha256: manifestSha };\n"),
        ],
        "expires while the recovery is verified",
    ),
    (
        "manifest read again after blob fetch",
        &[
            ("current.releases[manifestSha] = manifestText;", "current.releases[manifestSha] = bundle.manifest;"),
        ],
        "manifest text verified",
    ),
    (
        "binary upgrade unions disjoint timestamp keys",
        &[
            ("st.timestampFloorKeys = chainFloorKeys(st, timestampKeyIds(bootstrap.root_text));", "st.timestampFloorKeys = unionKeys(st.timestampFloorKeys ?? [], timestampKeyIds(bootstrap.root_text));"),
        ],
        "timestamp floor resets",
    ),
    (
        "back-forward cache page unpins",
        &[
            ("      if (event?.persisted) return;\n", ""),
        ],
        "back-forward cache",
    ),
    (
        "collection drops pins of open sessions",
        &[
            ("if (live && tab !== self && !live.has(tab)) {", "if (tab !== self) {"),
        ],
        "blob collection",
    ),
];

fn run_suite(module: &Path, filter: Option<&str>) -> (bool, String) {
    let mut cmd = Command::new("bun");
    cmd.args(["test", "web/tests/delivery.test.mjs"]);
    if let Some(filter) = filter {
        cmd.args(["-t", filter]);
    }
    let out = cmd
        .current_dir(root_dir())
        .env("EXACT_WEB_DELIVERY_MODULE", module)
        .env_remove("EXACT_WEB_DELIVERY_VECTORS")
        .output()
        .expect("bun test runs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

#[test]
fn seeded_web_delivery_mutations_are_refused() {
    let source = fs::read_to_string(root_dir().join("web/src/delivery.js")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let control = tmp.path().join("control.js");
    fs::write(&control, &source).unwrap();
    let (passed, text) = run_suite(&control, None);
    assert!(passed, "the unmutated copy must pass the suite:\n{text}");
    let mut failures = Vec::new();
    for (index, (name, edits, filter)) in SEEDS.iter().enumerate() {
        let mut text = source.clone();
        for (from, to) in edits.iter() {
            assert_eq!(
                text.matches(from).count(),
                1,
                "seed {name:?}: its anchor must match delivery.js exactly once: {from:?}"
            );
            text = text.replacen(from, to, 1);
        }
        let path = tmp.path().join(format!("seed-{index}.js"));
        fs::write(&path, text).unwrap();
        let (passed, output) = run_suite(&path, Some(filter));
        // The named test itself must fail; a module that cannot load fails no named test.
        let refused = !passed
            && output
                .lines()
                .any(|line| line.starts_with("(fail)") && line.contains(filter));
        if !refused {
            failures.push(format!(
                "seed {name:?} was not refused by {filter:?}:\n{output}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
