use super::*;

#[test]
fn selectable_paragraph_requires_a_native_apple_presenter() {
    let source = r#"component App:
  view:
    text "One mountain" user-select="text"
"#;
    let plan = compile(source);
    assert!(admit(&plan)
        .unwrap()
        .missing
        .contains_key("value.style.user_select"));
    for emit in [exact_core_link::emit_uikit, exact_core_link::emit_appkit] {
        emit(&plan, false, false, true, false).unwrap();
        assert!(emit(&plan, false, false, false, false).is_err());
        for other in [
            source.replace("user-select", "overflow-wrap=\"anywhere\" user-select"),
            source.replace(
                "    text",
                "    column overflow-wrap=\"anywhere\":\n      text",
            ),
            source.replace("    text", "    button:\n      text"),
            source.replace("user-select", "tabindex=0 user-select"),
            source.replace("user-select", "href=\"/open\" user-select"),
            source.replace("text \"One mountain\"", "view"),
            source.replace("=\"text\"", "=\"all\""),
            source
                .replace("=\"text\"", "=(on ? \"none\" : \"text\")")
                .replace("  view:", "  state on = true\n  view:"),
        ] {
            assert!(
                emit(&compile(&other), false, false, true, false).is_err(),
                "{other}"
            );
        }
    }
}

#[test]
fn selectable_paragraph_checks_every_component_mount_and_slot() {
    for (use_site, definition) in [
        ("      Reader()\n      column:\n        view:\n          Reader()", r#"component Reader:
  view:
    text "Read" user-select="text""#),
        ("      Wrapper():\n        view height=16\n      Wrapper():\n        text \"Read\" user-select=\"text\"", r#"component Wrapper:
  slot
  view:
    column:
      children"#),
    ] {
        let source = format!("component App:\n  view:\n    view:\n{use_site}\n{definition}\n");
        let plan = contract::compile_at_tier(&source,contract::ComponentTier::Frames).unwrap();
        assert!(!plan.component_uses.is_empty(),"{source}");
        // The compiler may inline a component under a button. Mutate the
        // existing mount so the shared definition and slot stay intact.
        let mut nested = plan.clone();
        let button = compile("component App:\n  view:\n    button:\n      text \"Open\"\n");
        let parent = if definition.contains("slot") {
            plan.component_slots.iter().next().unwrap().parent.unwrap()
        } else {
            let wrapper = plan.component_uses.iter().last().unwrap().parent.unwrap();
            plan.node(wrapper).parent.unwrap()
        };
        nested.nodes.to_mut()[parent.0 as usize].node_type=button.nodes.iter().next().unwrap().node_type;
        for emit in [exact_core_link::emit_uikit,exact_core_link::emit_appkit] {
            emit(&plan,false,false,true,false).unwrap();
            let refusal=emit(&nested,false,false,true,false).err();
            assert!(refusal.as_ref().is_some_and(|s|s.contains("user_select")), "{source}: {refusal:?}");
        }
    }
}
