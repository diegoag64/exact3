use super::{record::*, record_json};
use exact_apple_tool::{build::Product, ledger, Result};
use serde_json::Value;
use std::{fs, path::PathBuf, time::SystemTime};

struct Scratch(PathBuf);
impl Scratch {
    fn new(label: &str) -> Self {
        let stamp = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path = exact_apple_tool::root().join("target").join(format!(
            "record-device-bytes-{label}-{}-{stamp}",
            std::process::id(),
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir_all(path.join(IMAGE_LIMITS).parent().unwrap()).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn recording_refuses_implicit_growth_and_writes_only_allowed_rows() -> Result<()> {
    let scratch = Scratch::new("growth");
    let ledger_path = scratch.0.join("apple/ledger.toml");
    let limits_path = scratch.0.join(IMAGE_LIMITS);
    let original = "[fixture]\n\"headers-alignment-and-linkedit\" = 20 # why: The fixture retains its header and alignment bytes.\n\"rust:fixture\" = 10 # old cause\n\n[other]\n\"headers-alignment-and-linkedit\" = 50\n";
    let limits = "[fixture]\nexecutable_bytes = 30 # prior\nbundle_bytes = 30\n[other]\nexecutable_bytes = 50\nbundle_bytes = 50\n";
    fs::write(&ledger_path, original).unwrap();
    fs::write(&limits_path, limits).unwrap();
    let product = Product {
        bundle: Default::default(),
        executable: Default::default(),
        identifier: String::new(),
        executable_bytes: 31,
        bundle_bytes: 31,
        ledger: [(ledger::UNOWNED.into(), 20), ("rust:fixture".into(), 11)].into(),
    };
    let names = ["fixture", "other"];
    let cause = "The fixture links one byte.";
    for growth in [None, Some("fixture")] {
        assert!(Mode::parse(None, growth, &names)?.is_none());
    }
    let recorded: std::collections::BTreeMap<String, ledger::Ledger> =
        toml::from_str(original).unwrap();
    let passive = ledger::check("fixture", &product.ledger, &recorded["fixture"], 31, 31);
    assert!(passive[0].contains("difference +1 bytes"), "{passive:?}");
    assert_eq!(fs::read_to_string(&ledger_path).unwrap(), original);

    for growth in [None, Some("other")] {
        let mode = Mode::parse(Some(cause), growth, &names)?.unwrap();
        let mut batch = Batch::open(&scratch.0, mode, Some(IMAGE_LIMITS))?;
        assert!(!batch.product("fixture", &product, vec![])?);
        let refused = batch.finish(None).unwrap_err().to_string();
        assert!(refused.contains("name fixture"), "{refused}");
        assert_eq!(fs::read_to_string(&ledger_path).unwrap(), original);
        assert_eq!(fs::read_to_string(&limits_path).unwrap(), limits);
    }

    let mode = Mode::parse(Some(cause), Some("fixture"), &names)?.unwrap();
    let mut batch = Batch::open(&scratch.0, mode, Some(IMAGE_LIMITS))?;
    assert!(batch.product("fixture", &product, vec![])?);
    let written = batch.finish(None).unwrap_err().to_string();
    assert!(written.contains("wrote 3 changed readings"), "{written}");
    assert_eq!(
        fs::read_to_string(&ledger_path).unwrap(),
        original.replace("10 # old cause", &format!("11 # why: {cause}")),
        "an unchanged group keeps its earlier cause"
    );
    assert_eq!(
        fs::read_to_string(&limits_path).unwrap(),
        limits
            .replace("30 # prior", &format!("31 # why: {cause}"))
            .replace("30\n", &format!("31 # why: {cause}\n"))
    );

    for bad_cause in ["", " \t ", "two\nlines"] {
        let error = Mode::parse(Some(bad_cause), None, &names)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("nonempty, single-line cause"), "{error}");
    }
    Ok(())
}

#[test]
fn recording_a_shrink_preserves_unrelated_device_rows() -> Result<()> {
    let scratch = Scratch::new("shrink");
    let json_path = scratch.0.join("apple/tool/tests/images/main-products.json");
    fs::create_dir_all(json_path.parent().unwrap()).unwrap();
    let name = "text-line-height";
    let template = include_str!("../images/main-products.json");
    fs::write(&json_path, template).unwrap();
    let template: Value = serde_json::from_str(template).unwrap();
    let before = &template[name];
    let baseline = before["executable_bytes"].as_u64().unwrap() - 32_768;
    let mut rows = record_json::Records::open(&scratch.0)?;
    rows.stage(
        name,
        record_json::Measured {
            bytes: baseline,
            digest: before["content_sha256"].as_str().unwrap().into(),
            raw_digest: before["sha256"].as_str().unwrap().into(),
            sections: Default::default(),
        },
        "The temporary baseline already returned two pages.",
    )?;
    let original = rows.finish()?.after;
    fs::write(&json_path, &original).unwrap();
    let smaller = baseline - 1;
    let ledger_path = scratch.0.join("apple/ledger.toml");
    fs::write(
        &ledger_path,
        format!(
            "[{name}]\n\"{}\" = {baseline}\n\"rust:removed\" = 1\n",
            ledger::UNOWNED
        ),
    )
    .unwrap();
    let product = Product {
        bundle: Default::default(),
        executable: Default::default(),
        identifier: String::new(),
        executable_bytes: smaller,
        bundle_bytes: smaller,
        ledger: [(ledger::UNOWNED.into(), smaller)].into(),
    };
    let cause = "The fixture returns code and padding.";
    let mode = Mode::parse(Some(cause), None, &[name])?.unwrap();
    let mut batch = Batch::open(&scratch.0, mode, None)?;
    let mut rows = record_json::Records::open(&scratch.0)?;
    let reading = record_json::Measured {
        bytes: product.executable_bytes,
        digest: "new content digest".into(),
        raw_digest: "new raw digest".into(),
        sections: Default::default(),
    };
    let changes = rows.changes(name, &reading)?;
    assert!(batch.product(name, &product, changes)?);
    rows.stage(name, reading, batch.cause())?;
    let written = batch.finish(Some(rows.finish()?)).unwrap_err().to_string();
    assert!(written.contains("wrote 5 changed readings"), "{written}");
    let recorded = fs::read_to_string(&json_path).unwrap();
    let new: Value = serde_json::from_str(&recorded).unwrap();
    assert_eq!(new[name]["why"], cause);
    assert_eq!(new[name]["executable_bytes"], product.executable_bytes);
    assert_eq!(new[name]["content_sha256"], "new content digest");
    assert_eq!(
        recorded.split_once("  \"text-line-height\"").unwrap().0,
        original.split_once("  \"text-line-height\"").unwrap().0,
    );
    let text = fs::read_to_string(&ledger_path).unwrap();
    assert_eq!(
        text,
        format!(
            "[text-line-height]\n\"headers-alignment-and-linkedit\" = {smaller} # why: {cause}\n"
        )
    );
    Ok(())
}

#[test]
fn competing_recorders_wait_and_refuse_a_stale_snapshot() -> Result<()> {
    use std::{sync::mpsc, thread, time::Duration};

    let scratch = Scratch::new("locking");
    let path = scratch.0.join("apple/ledger.toml");
    let first = "[images]\n\"headers-alignment-and-linkedit\" = 20\n[text-line-height]\n\"headers-alignment-and-linkedit\" = 30\n";
    fs::write(&path, first).unwrap();
    fs::create_dir_all(scratch.0.join("target")).unwrap();
    let lock = fs::File::create(scratch.0.join("target/apple-ledger-record.lock")).unwrap();
    lock.lock().unwrap();
    let mode = Mode::parse(Some("Typography shrinks."), None, &["text-line-height"])?.unwrap();
    let mut waiting = Batch::open(&scratch.0, mode, None)?;
    let product = Product {
        bundle: Default::default(),
        executable: Default::default(),
        identifier: String::new(),
        executable_bytes: 29,
        bundle_bytes: 29,
        ledger: [(ledger::UNOWNED.into(), 29)].into(),
    };
    assert!(waiting.product("text-line-height", &product, vec![])?);
    let (started, entered) = mpsc::channel();
    let (finished, outcome) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(move || {
            started.send(()).unwrap();
            finished
                .send(waiting.finish(None).unwrap_err().to_string())
                .unwrap();
        });
        entered.recv().unwrap();
        let while_locked = outcome.recv_timeout(Duration::from_millis(300));
        let committed = first.replace("= 20", "= 19 # why: Images shrinks.");
        fs::write(&path, &committed).unwrap();
        drop(lock);
        assert_eq!(while_locked, Err(mpsc::RecvTimeoutError::Timeout));
        let refused = outcome.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(refused.contains("changed while recording"), "{refused}");
        assert_eq!(fs::read_to_string(&path).unwrap(), committed);
    });
    Ok(())
}

#[test]
fn recording_a_new_digest_retires_the_old_control_pair() -> Result<()> {
    let scratch = Scratch::new("unpaired");
    let path = scratch.0.join("apple/tool/tests/images/main-products.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // The shipped row loses its pair at the first recording, so the fixture carries its own.
    let mut baseline: Value =
        serde_json::from_str(include_str!("../images/main-products.json")).unwrap();
    let name = "hello";
    let pair = "paired control";
    baseline[name]["control_content_sha256"] = pair.into();
    fs::write(&path, serde_json::to_string_pretty(&baseline).unwrap()).unwrap();
    let prior = &baseline[name];
    let old_digest = prior["content_sha256"].as_str().unwrap();
    assert!(crate::recorded_payload_matches(prior, pair, old_digest));
    let reading = record_json::Measured {
        bytes: prior["executable_bytes"].as_u64().unwrap(),
        digest: "unpaired payload".into(),
        raw_digest: "unpaired raw payload".into(),
        sections: serde_json::from_value(prior["sections"].clone()).unwrap(),
    };
    let mut rows = record_json::Records::open(&scratch.0)?;
    rows.stage(name, reading, "Record the product reading.")?;
    let after: Value = serde_json::from_str(&rows.finish()?.after).unwrap();
    assert_eq!(after[name]["content_sha256"], "unpaired payload");
    assert!(!crate::recorded_payload_matches(
        &after[name],
        pair,
        "unpaired payload"
    ));
    assert!(after[name].get("control_content_sha256").is_none());
    Ok(())
}

#[test]
fn general_recording_leaves_navigation_experiment_readings_intact() -> Result<()> {
    let scratch = Scratch::new("navigation");
    let json_path = scratch.0.join("apple/tool/tests/images/main-products.json");
    fs::create_dir_all(json_path.parent().unwrap()).unwrap();
    let original = include_str!("../images/main-products.json");
    fs::write(&json_path, original).unwrap();
    let baseline: Value = serde_json::from_str(original).unwrap();
    let name = "navigation";
    let prior = &baseline[name];
    let mut reading = record_json::Measured {
        bytes: prior["executable_bytes"].as_u64().unwrap(),
        digest: prior["content_sha256"].as_str().unwrap().into(),
        raw_digest: prior["sha256"].as_str().unwrap().into(),
        sections: serde_json::from_value(prior["sections"].clone()).unwrap(),
    };
    assert_ne!(
        reading.sections["__TEXT,__text"],
        prior["linked_text_bytes"]
    );
    let product = Product {
        bundle: Default::default(),
        executable: Default::default(),
        identifier: String::new(),
        executable_bytes: reading.bytes,
        bundle_bytes: reading.bytes,
        ledger: [(ledger::UNOWNED.into(), reading.bytes)].into(),
    };
    fs::write(
        scratch.0.join("apple/ledger.toml"),
        format!("[{name}]\n\"{}\" = {}\n", ledger::UNOWNED, reading.bytes),
    )
    .unwrap();
    let mut rows = record_json::Records::open(&scratch.0)?;
    let cause = "The ordinary linked text section shrinks.";
    let mode = Mode::parse(Some(cause), Some(name), &[name])?.unwrap();
    let mut batch = Batch::open(&scratch.0, mode, None)?;
    assert!(
        !batch.product(name, &product, rows.changes(name, &reading)?)?,
        "an unchanged ordinary build stages a paired experiment reading"
    );
    let mode = Mode::parse(Some(cause), None, &[name])?.unwrap();
    let mut batch = Batch::open(&scratch.0, mode, None)?;
    let text = reading.sections.get_mut("__TEXT,__text").unwrap();
    *text -= 4;
    let expected_text = *text;
    assert!(batch.product(name, &product, rows.changes(name, &reading)?)?);
    rows.stage(name, reading, batch.cause())?;
    let recorded = batch.finish(Some(rows.finish()?)).unwrap_err().to_string();
    assert!(recorded.contains("wrote 1 changed readings"), "{recorded}");
    let mut expected = baseline;
    expected[name]["sections"]["__TEXT,__text"] = expected_text.into();
    expected[name]["why"] = cause.into();
    let actual: Value = serde_json::from_str(&fs::read_to_string(json_path).unwrap()).unwrap();
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn recording_a_code_shrink_still_requires_named_growth_approval() -> Result<()> {
    let scratch = Scratch::new("alignment");
    let path = scratch.0.join("apple/ledger.toml");
    let name = "fixture";
    let original = "[fixture]\n\"headers-alignment-and-linkedit\" = 20\n\"rust:fixture\" = 10\n\"resource:fixture\" = 8\n";
    fs::write(&path, original).unwrap();
    let mut product = Product {
        bundle: Default::default(),
        executable: Default::default(),
        identifier: String::new(),
        executable_bytes: 30,
        bundle_bytes: 37,
        ledger: [
            (ledger::UNOWNED.into(), 24),
            ("rust:fixture".into(), 6),
            ("resource:fixture".into(), 7),
        ]
        .into(),
    };
    let cause = "The fixture returns four code bytes and one resource byte.";
    let open = || {
        Batch::open(
            &scratch.0,
            Mode::parse(Some(cause), None, &[name])?.unwrap(),
            None,
        )
    };
    let mut batch = open()?;
    let staged = batch.product(name, &product, vec![])?;
    let written = batch.finish(None).unwrap_err().to_string();
    assert!(
        staged && written.contains("wrote 3 changed readings"),
        "{written}"
    );
    let updated = original
        .replace("20", &format!("24 # why: {cause}"))
        .replace("10", &format!("6 # why: {cause}"))
        .replace("8", &format!("7 # why: {cause}"));
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);

    let mut batch = open()?;
    product.ledger.insert("resource:fixture".into(), 8);
    product.bundle_bytes += 1;
    assert!(!batch.product(name, &product, vec![])?);
    let refused = batch.finish(None).unwrap_err().to_string();
    assert!(refused.contains("bundle_bytes"), "{refused}");

    let mut batch = open()?;
    product.ledger.insert("resource:fixture".into(), 7);
    product.bundle_bytes -= 1;
    product.ledger.insert("rust:fixture".into(), 7);
    product.ledger.insert(ledger::UNOWNED.into(), 23);
    assert!(!batch.product(name, &product, vec![])?);
    let refused = batch.finish(None).unwrap_err().to_string();
    assert!(refused.contains("rust:fixture"), "{refused}");

    let mut batch = open()?;
    product.ledger.insert("rust:fixture".into(), 6);
    product.ledger.insert(ledger::UNOWNED.into(), 24);
    assert!(!batch.product(
        name,
        &product,
        vec![Change::bytes("section.__TEXT,__text", Some(10), Some(11))]
    )?);
    let refused = batch.finish(None).unwrap_err().to_string();
    assert!(refused.contains("section.__TEXT,__text"), "{refused}");
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);

    product.ledger.insert("rust:fixture".into(), 7);
    product.ledger.insert(ledger::UNOWNED.into(), 23);
    let link_shrinks = || Change::bytes("section.__TEXT,__text", Some(10), Some(9));
    let mut batch = open()?;
    assert!(!batch.product(
        name,
        &product,
        vec![
            link_shrinks(),
            Change::bytes("section.__TEXT,__unwind_info", Some(4), Some(5)),
        ],
    )?);
    let refused = batch.finish(None).unwrap_err().to_string();
    assert!(
        refused.contains("section.__TEXT,__unwind_info"),
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);

    product.ledger.insert("rust:new".into(), 1);
    product.ledger.insert(ledger::UNOWNED.into(), 22);
    let mut batch = open()?;
    assert!(!batch.product(name, &product, vec![link_shrinks()])?);
    let refused = batch.finish(None).unwrap_err().to_string();
    assert!(refused.contains("rust:new: unrecorded group"), "{refused}");
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);
    product.ledger.remove("rust:new");
    product.ledger.insert("rust:fixture".into(), 14);
    product.ledger.insert(ledger::UNOWNED.into(), 16);

    let mut batch = open()?;
    let staged = batch.product(name, &product, vec![link_shrinks()])?;
    let refused = batch.finish(None).unwrap_err().to_string();
    assert!(
        !staged && refused.contains("difference +8 bytes"),
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);

    let mode = Mode::parse(Some(cause), Some(name), &[name])?.unwrap();
    let mut batch = Batch::open(&scratch.0, mode, None)?;
    assert!(batch.product(name, &product, vec![link_shrinks()])?);
    let written = batch.finish(None).unwrap_err().to_string();
    assert!(written.contains("wrote 3 changed readings"), "{written}");
    assert!(fs::read_to_string(&path)
        .unwrap()
        .contains(&format!("\"rust:fixture\" = 14 # why: {cause}")));
    Ok(())
}

#[test]
fn resource_only_recording_preserves_the_executable_explanation() -> Result<()> {
    let scratch = Scratch::new("resource-shrink");
    let name = "text-line-height";
    let path = scratch.0.join("apple/tool/tests/images/main-products.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = include_str!("../images/main-products.json");
    fs::write(&path, original).unwrap();
    let baseline: Value = serde_json::from_str(original).unwrap();
    let row = &baseline[name];
    let bytes = row["executable_bytes"].as_u64().unwrap();
    let reading = record_json::Measured {
        bytes,
        digest: row["content_sha256"].as_str().unwrap().into(),
        raw_digest: row["sha256"].as_str().unwrap().into(),
        sections: Default::default(),
    };
    let ledger_path = scratch.0.join("apple/ledger.toml");
    fs::write(
        &ledger_path,
        format!(
            "[{name}]\n\"{}\" = {bytes}\n\"resource:fixture\" = 2\n",
            ledger::UNOWNED
        ),
    )
    .unwrap();
    let product = Product {
        bundle: Default::default(),
        executable: Default::default(),
        identifier: String::new(),
        executable_bytes: bytes,
        bundle_bytes: bytes + 1,
        ledger: [
            (ledger::UNOWNED.into(), bytes),
            ("resource:fixture".into(), 1),
        ]
        .into(),
    };
    let cause = "A bundled resource loses one byte.";
    let mode = Mode::parse(Some(cause), None, &[name])?.unwrap();
    let mut batch = Batch::open(&scratch.0, mode, None)?;
    let mut rows = record_json::Records::open(&scratch.0)?;
    rows.product(&mut batch, name, &product, reading)?;
    let written = batch.finish(Some(rows.finish()?)).unwrap_err().to_string();
    assert!(written.contains("wrote 1 changed readings"), "{written}");
    let ledger = fs::read_to_string(&ledger_path).unwrap();
    assert!(ledger.contains(&format!("\"resource:fixture\" = 1 # why: {cause}")));
    let json = fs::read_to_string(&path).unwrap();
    let after: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(after[name]["why"], row["why"]);
    assert_eq!(json, original);
    Ok(())
}
