use super::*;
use crate::active::events;
use crate::control_emission::row_runtime;

#[test]
fn seeded_control_hooks_require_each_anchor_exactly_once() {
    let checkbox = include_str!("../tests/fixtures/native-checkbox.contract");
    for source in [
        checkbox.to_owned(),
        checkbox.replace("input=keep", "change=keep"),
        checkbox.replace("input=keep", "input=keep change=keep"),
        include_str!("../tests/fixtures/native-range.contract").to_owned(),
        include_str!("../tests/fixtures/native-select.contract").to_owned(),
    ] {
        let compiled = contract::compile(&source).unwrap();
        let plan = Plan::new(&compiled);
        let hooks = Hooks::for_plan(&plan);
        let anchor = "if(row.tag!=='input')node.onclick=row.press?node._door:null;";
        let dom = events::wire(&plan, &row_runtime(), anchor).unwrap();
        let dom = crate::bindings::dom(&dom, false, "", false).unwrap();
        hooks.binding_changed(dom.clone(), "").unwrap();
        let mut anchors = vec![
            "if(!node.composing&&node.value!==node.model)node.value=node.model;",
            "if(row.tag==='input'",
            "if(row.tag!=='input')",
            "node._press=row.press;",
            "node._press(e)",
            "for(const node of old.values())node.remove();",
            "input(node);",
            "function repair(node){if(node.model!==undefined&&!node.composing&&!node._eventComposing&&node.value!==node.model)node.value=node.model;}",
        ];
        if hooks.checked {
            anchors.push("if(name==='value'){");
        }
        if hooks.select {
            anchors.extend(["node.model=String(value);", "let node=old.get(row.key);"]);
        }
        anchors.extend(
            ["n._eventRun(e)", "n._events[id](e)"]
                .into_iter()
                .filter(|call| dom.contains(call)),
        );
        for anchor in anchors {
            assert_eq!(dom.matches(anchor).count(), 1, "{anchor}");
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(
                    hooks
                        .binding_changed(dom.replacen(anchor, &replacement, 1), "")
                        .is_err(),
                    "{anchor}"
                );
            }
        }
    }
}

#[test]
fn seeded_control_transaction_hooks_require_each_anchor_once() {
    let checkbox = include_str!("../tests/fixtures/native-checkbox.contract");
    let compiled = contract::compile(&checkbox.replace("input=keep", "")).unwrap();
    let plan = Plan::new(&compiled);
    let hooks = Hooks::for_plan(&plan);
    assert!(!hooks.mount().is_empty());
    let runtime = crate::mutation::full_transaction();
    hooks.platform_ended(runtime.to_owned()).unwrap();
    for (anchor, diagnostic) in [
        ("patch(r,prepared);", "dirty controlled input publication"),
        (
            "addEventListener('pagehide',event=>{",
            "controlled document snapshot",
        ),
    ] {
        assert_eq!(runtime.matches(anchor).count(), 1);
        for replacement in [String::new(), anchor.repeat(2)] {
            assert_eq!(
                hooks
                    .platform_ended(runtime.replacen(anchor, &replacement, 1))
                    .unwrap_err(),
                format!("{diagnostic} needs exactly one hook; restore its runtime anchor")
            );
        }
    }
}
