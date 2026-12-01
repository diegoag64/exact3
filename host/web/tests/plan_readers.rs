//! The generated decoder and the copied route reader read the same emitted plans. An app
//! with an origin collection, which the ordinary compile refuses for want of the
//! collection port, is read as the plan its ported envelope carries.

use exact_plan::{builder::PlanBuilder, Plan, TypeKind};
use std::{
    fs,
    io::Write,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn app_sources(dir: &Path, sources: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            if matches!(
                entry.file_name().to_str(),
                Some("assets" | "dist" | "target" | "node_modules")
            ) {
                continue;
            }
            let dir = entry.path();
            let source = dir.join("app.contract");
            if dir.join("app.json").is_file() && source.is_file() {
                sources.push(source);
            }
            app_sources(&dir, sources);
        }
    }
}

fn copied_reads(root: &Path, plans: &[(String, Vec<u8>)], accept: bool) -> bool {
    let mut child = Command::new("bun")
        .arg("host/web/tests/plan-readers.mjs")
        .arg(if accept { "accept" } else { "refuse" })
        .args(plans.iter().map(|(name, _)| name))
        .current_dir(root)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start Bun for the copied plan reader");
    let mut input = child.stdin.take().unwrap();
    for (_, bytes) in plans {
        input
            .write_all(&u32::try_from(bytes.len()).unwrap().to_le_bytes())
            .unwrap();
        input.write_all(bytes).unwrap();
    }
    drop(input);
    child
        .wait()
        .expect("wait for the copied plan reader")
        .success()
}

#[test]
#[ignore = "the plan-readers gate unit runs this cross-runtime app census"]
fn every_public_app_plan_decodes_in_both_readers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Vec::new();
    app_sources(&root.join("apps"), &mut sources);
    sources.sort();
    assert!(sources.len() >= 65, "retain the public app census");

    let (mut rust, mut ported) = (0, 0);
    let mut plans = Vec::new();
    let mut failures = Vec::new();
    for source in &sources {
        let name = source.strip_prefix(&root).unwrap().display();
        let bytes = match contract::compile_path_all(source, false) {
            Ok((plan, _)) => plan.encode(),
            // An app with an origin collection: the plan its envelope carries.
            Err(errors) if errors.len() == 1 && errors[0].id == "lower-collection-port" => {
                match contract::compile_path_ported(source) {
                    Ok(contract::PortCompiled::Collection(app)) => {
                        ported += 1;
                        app.plan.plan().encode()
                    }
                    other => {
                        let other = other.map(|_| "an ordinary plan");
                        failures.push(format!("{name}: the ported compile gives {other:?}"));
                        continue;
                    }
                }
            }
            Err(errors) => {
                failures.extend(
                    errors
                        .iter()
                        .map(|error| format!("{name}: compiler: {error}")),
                );
                continue;
            }
        };
        match Plan::decode(&bytes) {
            Ok(_) => rust += 1,
            Err(error) => failures.push(format!("{name}: generated decoder: {error}")),
        }
        plans.push((name.to_string(), bytes));
    }
    println!(
        "{} public apps: {} emitted plans ({ported} from a ported envelope), {rust} decoded in Rust",
        sources.len(),
        plans.len()
    );
    if !copied_reads(&root, &plans, true) {
        failures.push("the copied reader refused an emitted plan (see Bun output)".into());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "the plan-readers gate unit tests the base and extended framing"]
fn both_readers_check_extended_plan_framing() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut builder = PlanBuilder::new(1, 1);
    let number = builder.primitive(TypeKind::Number);
    let mut base = builder.plan().encode();
    base.extend_from_slice(&0_u32.to_le_bytes());

    builder.list_with_maximum(number, NonZeroU32::new(2));
    let extended = builder.plan().encode();
    let extension_count = extended.len() - 4 * (builder.plan().list_maxima.len() + 1);
    // The required query count is directly before the extension count.
    let mut missing_query_count = extended.clone();
    missing_query_count.drain(extension_count - 4..extension_count);
    let mut empty_extension = extended;
    empty_extension.truncate(extension_count + 4);
    empty_extension[extension_count..].copy_from_slice(&0_u32.to_le_bytes());

    let invalid = [
        ("base writes its omitted zero count".into(), base),
        (
            "extended omits a required count".into(),
            missing_query_count,
        ),
        ("extended has no extension rows".into(), empty_extension),
    ];
    let copied_invalid = copied_reads(&root, &invalid, false);
    let accepted: Vec<_> = invalid
        .iter()
        .filter(|(_, bytes)| Plan::decode(bytes).is_ok())
        .map(|(name, _)| name)
        .collect();
    builder.query_param("q");
    let bytes = builder.finish().unwrap().encode();
    let decoded = Plan::decode(&bytes);
    let copied_valid = copied_reads(
        &root,
        &[("extended includes a query row".into(), bytes)],
        true,
    );
    assert!(
        copied_valid && copied_invalid && accepted.is_empty() && decoded.is_ok(),
        "generated decoder accepted {accepted:?} and decoded the control as {decoded:?}"
    );
}
