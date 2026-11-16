use super::*;
#[test]
fn hello_links_core_and_notes_links_only_its_admitted_capabilities() {
    for (app, expected) in [("hello", vec![]), ("notes", vec!["router"])] {
        let plan =
            contract::compile_path_mapped(&crate::root().join(format!("apps/{app}/app.contract")))
                .unwrap()
                .0;
        let (_, source) = swift(&plan.encode()).unwrap();
        let calls: Vec<_> = NAMES
            .iter()
            .filter(|name| source.contains(&format!("exact_links_{name}(links)")))
            .copied()
            .collect();
        assert_eq!(calls, expected, "{app}");
    }
}
#[test]
fn unknown_admission_name_refuses_generation() {
    assert!(emit(&["unrecognised"]).is_err());
}

#[test]
fn all_links_seed_is_refused_by_hello_selection() {
    let plan = contract::compile_path_mapped(&crate::root().join("apps/hello/app.contract"))
        .unwrap()
        .0;
    let (_, expected) = swift(&plan.encode()).unwrap();
    let (_, seeded) = emit(NAMES).unwrap();
    assert_ne!(
        seeded, expected,
        "linking every capability must fail the same generated-source comparison"
    );
}

#[test]
fn route_free_presenter_omits_navigation_source() {
    let plan = contract::compile_path_mapped(&crate::root().join("apps/hello/app.contract"))
        .unwrap()
        .0;
    let (_, source) = swift(&plan.encode()).unwrap();
    assert!(
        source.contains("func presentEntries() throws {}"),
        "route-free presenter still compiles navigation"
    );
}

#[test]
fn unused_appearance_is_absent_from_hello_and_reached_by_notes() {
    for (app,wanted) in [("hello",false),("notes",true)] {
        let plan=contract::compile_path_mapped(&crate::root().join(format!("apps/{app}/app.contract"))).unwrap().0;
        assert_eq!(appearance(&plan),wanted,"{app}");
    }
}

#[test]
fn hello_reaches_no_heading_adapter() {
    let plan=contract::compile_path_mapped(&crate::root().join("apps/hello/app.contract")).unwrap().0;
    assert!(!heading(&plan));
}

#[test]
fn native_sources_follow_the_control_kinds_the_plan_reaches() {
    for (body, button, field) in [
        ("text \"Hello\"", false, false),
        ("button\n      text \"Action\"", true, false),
        ("input value=\"Value\"", false, true),
    ] {
        let plan = contract::compile(&format!("component Test\n  view\n    {body}\n")).unwrap();
        assert_eq!((native(&plan, "Button"), native(&plan, "Field")), (button, field));
    }
}

#[test]
fn scroll_maintenance_follows_the_scroll_kind_admission() {
    for (body,wanted) in [("text \"Hello\"",false),("scroll height=80\n      text \"Overflow\"",true)] {
        let plan = contract::compile(&format!("component Test\n  view\n    {body}\n")).unwrap();
        assert_eq!(native(&plan,"Scroll"),wanted);
    }
}
