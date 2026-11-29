use super::*;

#[test]
fn seeded_navigation_hooks_refuse_missing_and_duplicate_anchors() {
    let original = include_str!("route-links.js");
    for anchor in ["/*action*/", "/*owner*/", "/*listener*/", "/*startup*/"] {
        assert_route_hook_seeds(original, anchor, &[(anchor, "")]);
    }
}

fn assert_route_hook_seeds(source: &str, anchor: &str, hooks: &[(&str, &str)]) {
    assert!(checked_route_hooks(source.into(), hooks).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        let changed = source.replace(anchor, &replacement);
        let refusal = checked_route_hooks(changed, hooks).unwrap_err();
        assert!(refusal.contains(anchor), "{refusal}");
        eprintln!("{refusal}");
    }
}
#[test]
fn seeded_plain_heading_hooks_refuse_missing_and_duplicate_anchors() {
    let plan =
        contract::compile(include_str!("../../apps/web-fixture/routes/app.contract")).unwrap();
    let plan = Plan::new(&plan);
    let retained = crate::route_scroll::enabled(&plan);
    let kinds = scroll_kinds(&plan);
    let source =
        scroll_session(&plan, &kinds, retained, true, false, false, (false, false)).unwrap();
    let emitted = session(&plan, false, false, false, (false, false)).unwrap();
    assert!(emitted.contains("function routeHeading(node)"));
    for &(anchor, _) in PLAIN_HEADING {
        assert_route_hook_seeds(&source, anchor, PLAIN_HEADING);
    }
    assert_route_hook_seeds(&source, HEADING_CHILD, &[(HEADING_CHILD, "")]);
}
#[test]
fn routed_helpers_hold_their_raw_and_brotli_ceilings() {
    use std::io::Write;
    let links = contract::compile(include_str!(
        "../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let navigate = contract::compile(include_str!(
        "../../apps/web-fixture/routes/navigate/app.contract"
    ))
    .unwrap();
    let (links, navigate) = (Plan::new(&links), Plan::new(&navigate));
    let view = crate::resource::children(&links, None, None, &mut Census::default()).unwrap();
    let ink = view
        .split_once("((v)=>{if(v==='inherit')")
        .map(|(_, tail)| {
            [
                "((v)=>{if(v==='inherit')",
                tail.split_once("})(").unwrap().0,
                "})",
            ]
            .concat()
        })
        .unwrap_or_default();
    let links_script = navigation_helpers(&links, false, false, false, false, false).unwrap();
    let navigate_script = navigation_helpers(&navigate, false, false, false, false, false).unwrap();
    let helpers = [
        ("routed_link_ink", ink),
        ("routed_link_input", links_script),
        ("navigate_input", navigate_script),
        (
            "navigate_attachment",
            crate::active::events::runtime(&navigate, false),
        ),
        ("routed_href", include_str!("route-href.js").into()),
        (
            "fragment_href",
            fragment_href(include_str!("route-href.js")).unwrap(),
        ),
    ];
    let limits: toml::Value = crate::recorded::ratchets();
    let mut failures = vec![];
    for (name, source) in helpers {
        let mut compressed = vec![];
        {
            let mut encoder = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
            encoder.write_all(source.as_bytes()).unwrap();
        }
        println!(
            "HELPER_BYTES {name} {}/{} raw/Brotli",
            source.len(),
            compressed.len()
        );
        for (key, size) in [("raw", source.len()), ("brotli", compressed.len())] {
            let limit = limits[name][key].as_integer().unwrap() as usize;
            let accepts = |size| size <= limit;
            if !accepts(size) {
                failures.push(format!("{name}.{key}: {size}/{limit}"));
            }
            assert!(!accepts(limit + 1), "growth seed");
            assert!(accepts(0), "shrinkage");
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_initializer_hooks_refuse_missing_and_duplicate_anchors() {
    for own in [false, true] {
        let runtime = select_template(include_str!("route-instances.js"), "mixed-kept", own);
        let runtime = select_template(&runtime, "owner-kept", own);
        for (from, to) in [
            (
                "function routeLocal(slot,key){",
                "function routeLocal(slot,key,init){",
            ),
            ("{value:read()[slot]}", "{value:init?init():read()[slot]}"),
        ] {
            assert_route_hook_seeds(&runtime, from, &[(from, to)]);
        }
    }
}

#[test]
fn seeded_fallback_root_hook_refuses_missing_and_duplicate_anchors() {
    let anchor = "/*fallback.root*/";
    for expanded in [false, true] {
        let source = select_template(include_str!("route-session.js"), "fallback", true);
        let source = select_template(&source, "tabs", expanded);
        assert_route_hook_seeds(&source, anchor, &[(anchor, "routeRows[0]")]);
    }
}

#[test]
fn seeded_fragment_href_hook_refuses_missing_and_duplicate_names() {
    let source = include_str!("route-href.js");
    let anchor = "function routeHref(";
    assert!(fragment_href(source).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        assert!(fragment_href(&source.replace(anchor, &replacement)).is_err());
    }
}

#[test]
fn seeded_route_frame_requires_one_node() {
    let source = "key:'n7'+k,attrs:{";
    assert!(route_frame(source.into(), 7).is_ok());
    assert!(route_frame(String::new(), 7).is_err());
    assert!(route_frame(source.repeat(2), 7).is_err());
}

#[test]
fn a_key_reading_only_an_outer_item_does_not_select_the_framed_heading_walk() {
    let plan = contract::compile(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  state count = 0
  action open
    nav = push(nav, "/detail")
  action follow(url: string)
    nav = go(nav, url)
  view
    column navigationKey=`${top(nav).id}` navigate=follow
      button press=open
        text `${count}`
      for visit in stack(nav) key=visit.id
        for item in [1] key=item
          column navigationKey=`${visit.id}`
            text `${item}`
"#,
    )
    .unwrap();
    let plan = Plan::new(&plan);
    assert!(!plan.nodes.iter().any(|node| entry_frame(&plan, &node)));
    let script = session(&plan, false, false, false, (false, false)).unwrap();
    assert!(
        script.contains("function routeHeading(node)"),
        "plain heading walk"
    );
    assert!(
        script.contains("r.querySelector(`[data-k$="),
        "keyed arrival pane"
    );
}

#[test]
fn visit_params_follow_the_published_continuation() {
    let source = include_str!("../tests/routes/cold-visit-reload.contract");
    let compiled = contract::compile(source).unwrap();
    let mut plan = Plan::new(&compiled);
    assert!(crate::regions::eligible(&plan) && crate::regions::can_defer(&plan));
    fn emits_params(plan: &Plan<'_>, deferred: bool, continuation: bool) -> bool {
        session(plan, deferred, continuation, false, (false, false))
            .unwrap()
            .contains("const mint=(row,url,params")
    }
    assert!(!emits_params(&plan, false, false), "full entry");
    assert!(emits_params(&plan, true, true), "published continuation");
    plan.facts.development = true;
    assert!(!emits_params(&plan, false, false), "development entry");
    let forced = source
        .replace(
            "  view\n",
            "  action pushDetail\n    nav = push(nav, \"/detail\")\n  view\n",
        )
        .replace(
            "      if top(nav).name == \"other\"",
            "      button press=pushDetail\n        text \"Push detail\"\n      if top(nav).name == \"other\"",
        );
    let compiled = contract::compile(&forced).unwrap();
    let plan = Plan::new(&compiled);
    assert!(crate::regions::eligible(&plan) && !crate::regions::can_defer(&plan));
    assert!(!emits_params(&plan, true, false), "inline fallback");
    assert!(emits_params(&plan, true, true), "forced continuation");
}

#[test]
fn a_live_single_stack_uses_the_open_branch_only_for_open() {
    let compiled = contract::compile(include_str!(
        "../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let mut plan = Plan::new(&compiled);
    let guard = "op==='open'||!stack.length";
    assert!(!session(&plan, false, false, false, (false, false))
        .unwrap()
        .contains(guard));
    plan.facts.development = true;
    assert!(session(&plan, false, false, false, (false, false))
        .unwrap()
        .contains(guard));
}
