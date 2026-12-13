use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "6ebbee7b5a43a513a25e91358941ca84fd0c53251b0848cfea448b4344424528",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "0d40c99827d21b1690fc6ca9e85bbe09b84c44f7ae3e53a1bf0ca29470a92c09",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "26c5af3ff8f6a4c6ee702d3c476f0eaa5513b2383b4b1967dccd0b9aad5f4e36",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "1be5de493cdf9ef38614e41e144ac34ea7c5a79e97c12102b1a6a83b9680f2c8",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "27d7fe99ae7bd52e8091843ec54fcaade9f18ba756219a479276e8528f2bcfad",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "bbd9291110cb06a373979f77e1362861f778b16191ea65cf2c62f947242f2e8e",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "1b1ab6a7524d9b31eff49d3ba60ad3add85829983ce36f01e71655658b30edb7",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "8b57768cadec7dea8b15d100bd89667792ba4fd8bb2e729b2892bf93e9c01e32",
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
            "8f1153d5ee58b2b62740eba001493b9f53f7402bdd6ad58e0e157bdef63a3a86",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "1c6e2144d466feb23d88050ddd874d88493f092f2bf4c154a7974b4581eb0e33",
        ),
        (
            "feOrder",
            "25df767c0191aef335ad5daaaa9f9886d03600139b6edfb3c86616f35b631077",
        ),
        (
            "textX",
            "338e835c2415f052809fe2b51daf4d9bbff703b353513ba67a51395c08ad31db",
        ),
        (
            "textY",
            "a01e064eacd21444f0c79a83e0832809e25a0252cccc2f8cdf4734e12fbe1da6",
        ),
        (
            "textDx",
            "d524c0614b3db8df60a06b6fe5253be915a508ea9222018294b74720076f06b8",
        ),
        (
            "textDy",
            "46c3500fd7808ae8afd8fbb64544e59d8b30914bddbdf7c4dd44d1b3f5b070db",
        ),
    ];
    let lights = [
        (
            "lightX",
            "f1cbba59ea04e1733d65cf48fdfae94237faa39db930494875ef3dacee7076a0",
        ),
        (
            "lightY",
            "442b76ed0ceb8314757bbfbd89dcfd19e2159ba16dbd99466c654209ab4f4b24",
        ),
        (
            "lightZ",
            "232123ba9ce2051254a319350ce92c185ed1e815614977e448d7a29d8d45747e",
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
