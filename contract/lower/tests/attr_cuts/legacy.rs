use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "cd395f5958f2279714a9dc1ffaf52b182814bb75761c3ca5e04a8580dc100f31",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "bc08aaa2d95da086e57f5499e938d3f682553a67e27013ca2a9ddb2acbd55847",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "aba7a5ddfa8fb61357d04f16ef68723c48a929d23b4d51cce044dc728e610b47",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "634c57e9552750a99b807f09855ffedc9d0f1e73c43a8bd91676d528daaf362a",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "fb46fba62de83dc61b1c56e254ff01be2cd1249cce3dbbd1172b6acc2ff9b431",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "7527166626e5834d6a73535e8ed3138f7eba0e0c837568cc336d726769754b0c",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "68bcbd0f36766aa82e09b552b171e85c52162f81182411eab619ba9bb5054fb7",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "694a7d4508b1985b8c9d1e924b70eef943c188d590ddb283cab09e0e3112f65d",
        ),
    ];
    for mapped in [false, true] {
        let outcomes: Vec<_> = legacy
            .iter()
            .filter_map(|(view, expected)| match lower(view, mapped) {
                Ok(plan) if sha(&plan) == *expected => None,
                Ok(plan) => Some(format!("{view}: {} != {expected}", sha(&plan))),
                Err(errors) => Some(format!("{view}: {errors:?}")),
            })
            .collect();
        assert!(outcomes.is_empty(), "{}", outcomes.join("\n"));
        refused(
            "button \"OK\" -exact-press-opacity-to=0.5",
            "`:active`",
            mapped,
        );
    }
}

#[test]
fn grouped_list_requires_list_style_directly() {
    for style in ["inset-grouped", "grouped", "plain"] {
        let view = format!("list listStyle=\"{style}\"");
        for mapped in [false, true] {
            let plan = lower(&view, mapped).unwrap();
            let row = plan
                .nodes
                .iter()
                .flat_map(|node| node.bindings.iter())
                .map(|id| plan.binding(id))
                .find(|row| row.kind == BindingKind::Prop && row.id == PropId::ListStyle as u16)
                .unwrap();
            assert!(row.written, "{view}");
        }
    }
}

#[test]
fn proposed_replacements_select_different_bindings() {
    for (old, new) in [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "image \"/icon.png\" accent-color=\"red\"",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "image \"symbol:add\" color=\"red\"",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "button \"OK\" accent-color=\"red\"",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "svg width=32 height=32 color=\"red\"",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "button \"OK\" appearance=\"none\"\n      :active\n        opacity=0.5",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "video \"/clip.mp4\" wakelock=\"screen\"",
        ),
    ] {
        for mapped in [false, true] {
            assert_ne!(digest(old, mapped), digest(new, mapped), "{old}\n{new}");
        }
    }
}

#[test]
fn tint_keeps_motion_and_the_shared_and_disabled_values() {
    let source = r#"keyframes Tint
  from -exact-tint-color="red"
  to -exact-tint-color="blue"

style Ink
  -exact-tint-color="red"

component App
  state muted = true
  view
    image "/icon.png" class=Ink disabled=muted transition="-exact-tint-color 1s" animation="Tint 1s"
      :disabled
        -exact-tint-color="gray"
"#;
    for mapped in [false, true] {
        assert_eq!(
            sha(&compile(source, mapped).unwrap()),
            "d5d226a21e3f264976edf547e34b18d86b02c2703c2699b439cc13f1bec0946a",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "c510d666975921e19b69e8aec729ccf392d8179a188b65c6cbaa93c19c876464",
        ),
        (
            "feOrder",
            "5b14a14dc004f77d38620a08f395e1955433767f8591a5ad1e67c4bf72dbf45a",
        ),
        (
            "textX",
            "54a919b4530c89f38f9bb53b1baa8e2141c6d3984d6e5dfa80ab26e1ab665de7",
        ),
        (
            "textY",
            "f8489c5a540ab329f391275b7674d41acc0b1615e32fba5c9960755c2accc258",
        ),
        (
            "textDx",
            "c04f07dd924990a595e3d9f6b276abee3acd68fe4475db23e6a4416db9c46dcd",
        ),
        (
            "textDy",
            "15ae491fee63acc5084100d0b3cd811af4e0befb5aa357722e5335fb9ece5750",
        ),
    ];
    let lights = [
        (
            "lightX",
            "c822b24dfd9a7a29f2dce20d7632620dc39987b33062b7efc59618e7b4bcfa43",
        ),
        (
            "lightY",
            "5375d068702093a8c6869cf3138eba332d4020f6a9c0cea20158f960d1111961",
        ),
        (
            "lightZ",
            "76afb4ed2294460366d6bf68e5d5a034d8e102c7d1b84e44ee50374912dd5755",
        ),
    ];
    for mapped in [false, true] {
        for (old, prior) in text {
            assert_eq!(
                digest(&format!("text \"Words\" {old}=\"2\""), mapped),
                prior,
                "{old}"
            );
        }
        for (old, prior) in lights {
            assert_eq!(digest(&svg("feOffset", old, "2"), mapped), prior, "{old}");
        }
    }
}
