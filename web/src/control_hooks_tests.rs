use super::*;

#[test]
fn seeded_control_hooks_require_each_anchor_exactly_once() {
    let plan = contract::compile(
        &include_str!("../tests/fixtures/native-checkbox.contract")
            .replace("input=keep", "input=keep change=keep"),
    )
    .unwrap();
    let hooks = Hooks::for_plan(&Plan::new(&plan), false);
    let rows = hooks.rows("dropPins(node);", false);
    assert!(rows
        .remove()
        .contains("controlDrop(node);dropPins(node);node.remove();"));
    for template in ["before", "/*control.visit*//*control.visit*/"] {
        assert!(parts(template, &[("visit", "")]).is_err());
    }
}
