use exact_apple_tool::{ledger::Ledger, root};
use std::{collections::BTreeMap, fs};

const PLAN_RESOURCE: &str = "resource:hello.plan";

fn plan_bytes(app: &str, source: Option<&str>) -> Result<u64, String> {
    let path = root().join(format!("apps/{app}/app.contract"));
    let compiled = match source {
        Some(source) => contract::compile_path_source_mapped(&path, source),
        None => contract::compile_path_mapped(&path),
    };
    let (plan, _) = compiled.map_err(|error| format!("device.{app}.plan_bytes: {error}"))?;
    Ok(plan.encode().len() as u64)
}

fn check_plan(app: &str, limit: u64, source: Option<&str>) -> Result<u64, String> {
    let bytes = plan_bytes(app, source)?;
    if bytes > limit {
        return Err(format!(
            "device.{app}.plan_bytes: recorded {limit}, measured {bytes}, difference +{} bytes exceeds its ceiling; remove plan bytes",
            bytes - limit
        ));
    }
    Ok(bytes)
}

#[test]
fn device_plans_stay_within_their_ceilings() {
    let recorded: BTreeMap<String, Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).expect("read Apple device ledger");
    let mut failures = Vec::new();
    for app in ["hello", "notes"] {
        let limit = recorded
            .get(app)
            .and_then(|ledger| ledger.get(PLAN_RESOURCE))
            .copied()
            .ok_or_else(|| {
                format!("device.{app}.plan_bytes: record {PLAN_RESOURCE} in apple/ledger.toml")
            });
        match limit.and_then(|limit| check_plan(app, limit, None)) {
            Ok(bytes) => println!("{app}: {bytes} plan bytes"),
            Err(error) => failures.push(error),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn device_plan_ceiling_refuses_one_extra_source_byte() {
    let source = fs::read_to_string(root().join("apps/notes/app.contract")).unwrap();
    let anchor = r#"text "Save"#;
    assert_eq!(source.matches(anchor).count(), 1, "one Notes seed location");
    let seeded = source.replacen(anchor, &format!("{anchor}!"), 1);
    assert_eq!(seeded.len(), source.len() + 1);

    // The seed remains one byte over budget after unrecorded shrinkage.
    let original = plan_bytes("notes", None).unwrap();
    assert_eq!(check_plan("notes", original + 1, None), Ok(original));
    let error = check_plan("notes", original, Some(&seeded)).unwrap_err();
    assert_eq!(
        error,
        format!(
            "device.notes.plan_bytes: recorded {original}, measured {}, difference +1 bytes exceeds its ceiling; remove plan bytes",
            original + 1
        )
    );
}
