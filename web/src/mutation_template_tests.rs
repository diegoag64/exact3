use super::{route_turn, transaction_template, DELIVERY_MARKERS};

#[test]
fn seeded_local_control_selection_requires_the_declared_delivery_alternatives() {
    let source = include_str!("mutation.js");
    let local = transaction_template(source, true).unwrap();
    let full = transaction_template(source, false).unwrap();
    assert!(!local.contains("function deliver("));
    assert!(full.contains("function deliver("));
    for marker in DELIVERY_MARKERS {
        for replacement in [String::new(), marker.repeat(2)] {
            let seed = source.replacen(marker, &replacement, 1);
            assert!(transaction_template(&seed, true)
                .unwrap_err()
                .contains("delivery alternatives"));
        }
    }
}

#[test]
fn seeded_routed_turn_disallows_absent_and_duplicate_template_points() {
    let plan = contract::compile("component App\n  view\n    text \"Gate\"\n").unwrap();
    let runtime = transaction_template(include_str!("mutation.js"), false).unwrap();
    let plan = crate::plan::Plan::new(&plan);
    for visit in [false, true] {
        assert!(route_turn(&plan, runtime.clone(), visit, false).is_ok());
        for anchor in [
            "sync();gates();",
            "commitView();",
            "function commitView(){patch(r,prepared);}",
            "return {slots:read(),",
            "restore(saved.slots);",
        ] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(
                    route_turn(&plan, runtime.replace(anchor, &replacement), visit, false)
                        .unwrap_err()
                        .contains(anchor)
                );
            }
        }
    }
}

#[test]
fn seeded_window_turn_requires_the_draft_and_acceptance_points() {
    let compiled = contract::compile(
        "component App\n  state axis = \"density\"\n  action flip\n    setMode(axis, \"roomy\")\n  view\n    button \"Flip\" press=flip\n",
    )
    .unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let runtime = super::full_transaction();
    let wire = |template| crate::window_mode::turn(&plan, template, false);
    let installed = wire(runtime.clone()).unwrap();
    assert!(installed.contains("commitView();publishMode(mode);"));
    for anchor in [
        "/*mode.begin*/",
        "/*mode.body*/",
        "/*mode.accept*/",
        "/*mode.restore*/",
        "/*mode.refuse*/",
        "/*mode.publish*/",
    ] {
        assert_eq!(runtime.matches(anchor).count(), 1);
        for replacement in [String::new(), anchor.repeat(2)] {
            let seed = runtime.replacen(anchor, &replacement, 1);
            let reason = wire(seed).unwrap_err();
            assert!(reason.contains(anchor), "{reason}");
        }
    }
}
