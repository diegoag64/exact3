use super::*;

#[test]
fn seeded_unresolved_element_needs_proof_its_fields_are_ordinary() {
    let source = |alternative| {
        format!(
            r#"
routes nav
  tab home "/"
    detail "/detail"
component App
  view
    main
      for visit in stack(nav) key=visit.id
        column navigationKey=`${{visit.id}}`
          Draft()
component Draft
  state draft = ""
  action edit(value: string)
    draft = value
  view
    column
      input value=draft input=edit aria-label="Draft"
      input type=(draft == "" ? "text" : "{alternative}") aria-label="Field"
"#
        )
    };
    for (alternative, expected) in [("password", true), ("text", false)] {
        let mut compiled = contract::compile(&source(alternative)).unwrap();
        let site = compiled.nodes.len() - 1;
        compiled.nodes.to_mut()[site].node_type = NodeType::Control as u8;
        let plan = Plan::new(&compiled);
        let node = plan.node(exact_plan::NodesId(site as u32));
        assert!(crate::projection::nodes::plan_element(&plan, &node).is_err());
        assert_eq!(
            has_sensitive_field(&plan),
            expected,
            "unresolved field with a {alternative} arm"
        );
    }
}
