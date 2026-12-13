use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "a1e331ad1732e359293b73ced41138875efd0e1ff9b59906ed954445b7dcba56",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "1f8b56d0b74dbbdac9e5310d9d49542facf6fccda11a6b8f4906e97bcad3305e",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "4f8d4d4425f4a5433376ef918985e98f96529eff2cc61ccd4446bf0e5f849f2d",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "d8254c49550279e3ca9ffaffc0c274a141d86466a39d385ae5c8c2476b2f973c",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "03dee4c17cbfa44681e08ac85eafd20cbc7949ef62d85e410164622decac49cc",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "29a2633a33bffeaf84da2b4494f4c0c2c6ce535c18705b8a0c83a6b3e9dc2d21",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "1f91bc3f3730311640d6f5ba64edca4cd417fe8cf8c1914e6f5b0aa8a1cc93b5",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "a983ce1bea85ee37222860094ea6041faff7dc99fe4d87efa4c5cddcddfd2808",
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
            "389e15707f479fd4e2ddf9500a27799fd3074660cd55f66af20cd9d0754da1eb",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "330e02fd8ed076a6bb088ccae23c46c21c07707c7c0d6da10b75d076a3b56e1a",
        ),
        (
            "feOrder",
            "c6b322a42650e4d821a759f3912fb54f31856a0e2595b4c4ec37e919e088994e",
        ),
        (
            "textX",
            "12395861d4c89d786d1f19d640c7147319f24aa297ca71d7d4ed22a0bbf1d175",
        ),
        (
            "textY",
            "ad29020985d8332216478614c3a10ea1b55346e0778a2c5613a16d186e902a0e",
        ),
        (
            "textDx",
            "52ab44b674f96489ff83edd5aa8759301cfd90293fddda2bec7fa6f14ff6a354",
        ),
        (
            "textDy",
            "64429092bbbdeb230d47908d12562c1246efa8e241160452bf394936a56b7ce1",
        ),
    ];
    let lights = [
        (
            "lightX",
            "dc849bdf326a784b7622c9e17407d4e3c31d4ca54b368ea0ce7a120e9d09ad3b",
        ),
        (
            "lightY",
            "042b7cb4e1042f353ee28444e50769a7d99ff716c4bff5101985a86f02c3c5be",
        ),
        (
            "lightZ",
            "b096c20159b547f962802c05e034e4b88898603968473a82c0d739ccc89080d0",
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
