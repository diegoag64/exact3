//! Hello on the incremental core beside Hello on the current engine, both linked by the
//! core product's recipe (LLP 1190 C8): one first frame and the same presented ink, one
//! frame after a text size change, and launch to the first frame as interleaved cold
//! pairs, which the core must not lengthen.
use super::{check, distribution, geometry, ink, label_region, named, presented_screenshot, Check};
use exact_apple_tool::{
    build::{self, Options, Product},
    root,
    simulator::Simulator,
    Result,
};
use serde_json::{json, Value};

/// The first session's label is on screen where its scene puts it, at the first revision.
fn label(tree: &Value) -> Check {
    let session = &tree["sessions"][0];
    let node = &session["nodes"][0];
    check(
        node["class"] == "UILabel" && node["text"] == "Hello world",
        "tree has no hello label",
    )?;
    check(
        node["sceneFrame"] == node["frame"],
        "label frame differs from the scene",
    )?;
    check(session["revision"] == 1, "first revision is not 1")
}

/// The two engines' first frames: the same nodes, viewport and ink inside the label, and
/// none outside it.
fn same_frame(core: (&Value, &std::path::Path), current: (&Value, &std::path::Path)) -> Check {
    let (a, b) = (&core.0["sessions"][0], &current.0["sessions"][0]);
    check(
        a["nodes"] == b["nodes"] && a["viewport"] == b["viewport"],
        &format!(
            "the core presents {} in {}; the current engine {} in {}",
            a["nodes"], a["viewport"], b["nodes"], b["viewport"]
        ),
    )?;
    let on_core = ink(core.1, core.0, &[label_region(a)?])?;
    let on_current = ink(current.1, current.0, &[label_region(b)?])?;
    check(
        on_core.0[0] > 10 && on_core == on_current && on_core.1 == 0,
        &format!("the core's ink is {on_core:?}; the current engine's {on_current:?}"),
    )
}

/// The median of the paired differences is within the pairs' own spread. The proxy is wall
/// time in a simulator and scatters by tens of milliseconds, so this refuses only a core
/// that launches later by more than the pairs scatter; the counted reading of launch work
/// is the product test's (`engine/core-cost/tests/product.rs`).
fn not_slower(reading: &Value) -> Check {
    let median = reading["difference"]["medianMs"].as_f64().unwrap();
    let spread = reading["difference"]["spreadMs"].as_f64().unwrap();
    check(
        median <= spread,
        &format!("the core launches {median} ms later at the median of pairs spread {spread} ms"),
    )
}

#[test]
fn a_core_slower_than_the_pairs_scatter_is_refused() {
    let reading = |median: f64| json!({"difference": {"medianMs": median, "spreadMs": 40.}});
    assert!(not_slower(&reading(-16.)).is_ok());
    assert!(not_slower(&reading(41.)).is_err());
}

/// Launch to the first frame as ten process-cold pairs, one launch on each engine, the
/// order within a pair alternating so that neither engine always follows the other's exit.
fn cold_pairs(mut launch: impl FnMut(&str, &str) -> Result<f64>) -> Result<Value> {
    let (mut core, mut current) = ([0.; 10], [0.; 10]);
    for n in 0..10 {
        let order = if n % 2 == 0 {
            ["core", "current"]
        } else {
            ["current", "core"]
        };
        for product in order {
            let ms = launch(product, &format!("{product}-cold-{n}.json"))?;
            match product {
                "core" => core[n] = ms,
                _ => current[n] = ms,
            }
        }
    }
    let difference = std::array::from_fn(|n| core[n] - current[n]);
    Ok(
        json!({"core": distribution(&core), "current": distribution(&current),
        "difference": distribution(&difference),
        "boundary": "process start to the targetTimestamp of the first display-link callback after the first content commit; an in-process proxy, not the presented frame",
        "pairing": "ten process-cold pairs in alternating order; difference is core minus current; spread is max minus min"}),
    )
}

/// A launched product's tree and its settled screenshot. A newly created simulator can
/// show a system banner over the app, so the capture is taken again while anything but the
/// label is inked; the last capture is returned for the check to judge.
fn first_frame(
    device: &mut Simulator,
    product: &Product,
    name: &str,
) -> Result<(Value, std::path::PathBuf)> {
    let mut attempts = 0;
    loop {
        let (tree, pid) = device.launch(product, &format!("{name}.json"), &[])?;
        let shot = presented_screenshot(device, &format!("{name}.png"))?;
        device.stop(pid)?;
        let label = label_region(&tree["sessions"][0]);
        let clean = label.and_then(|label| ink(&shot, &tree, &[label]));
        attempts += 1;
        if attempts == 4 || clean.is_ok_and(|(_, outside)| outside == 0) {
            return Ok((tree, shot));
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

fn products() -> Result<(Product, Product)> {
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };
    Ok((
        build::build_core(options)?,
        build::build_core_seed(options)?,
    ))
}

#[test]
#[ignore = "builds Hello on both engines and launches them in a simulator"]
fn hello_on_the_core_presents_and_launches_as_the_current_engines_hello() {
    let (core, current) = products().unwrap();
    let mut device = Simulator::create().unwrap();
    device.install(&core).unwrap();
    device.install(&current).unwrap();
    let mut cases = Vec::new();
    let (tree, shot) = first_frame(&mut device, &core, "core").unwrap();
    named("the_cores_label_is_its_scenes", label(&tree), &mut cases);
    let (current_tree, current_shot) = first_frame(&mut device, &current, "current").unwrap();
    named(
        "both_engines_present_one_first_frame",
        same_frame((&tree, &shot), (&current_tree, &current_shot)),
        &mut cases,
    );
    geometry::text_size(&mut device, &core, &current, &tree, &mut cases);
    let reading = cold_pairs(|product, name| {
        let product = if product == "core" { &core } else { &current };
        let (tree, pid) = device.launch(product, name, &[])?;
        device.stop(pid)?;
        Ok(tree["launchProxyMs"]
            .as_f64()
            .ok_or("launch proxy missing")?)
    })
    .unwrap();
    named(
        "the_core_launches_no_later_than_the_pairs_scatter",
        not_slower(&reading),
        &mut cases,
    );
    let evidence =
        json!({"cases": cases, "core": core, "current": current, "launchProxy": reading});
    let path = root().join("target/skelios/evidence/core-hello.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    println!(
        "{}",
        serde_json::to_string(&evidence["launchProxy"]).unwrap()
    );
    let failed: Vec<_> = cases.iter().filter(|c| c["pass"] == false).collect();
    assert!(failed.is_empty(), "{failed:#?}");
}
