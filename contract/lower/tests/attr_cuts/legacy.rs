use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "32812f0844a56d995dca175bdbe6390635a495548db224872714ef53795a74d4",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "c7b126c8cd514bef584ce4eb89fcac15b80d13df750da0dbbd999f8a586d9fca",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "b5afd1a895bfe2af21a707513d1d189e15fd74a45c6f012c923340766c28d550",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "d27c770be753baf4f29672aa47af1bf725a7156d1b686db99ef0116e51695112",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "ce4331f1b1dda598337b072515b716836f3a323503c4fe55980ceeca0958ab6b",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "572ebbde6ec6bf86fdbcb60ad6d1076e9c88a3f249b854878c42c468c6ceb7d0",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "46df2be1aded56a8c8b0395f0d42936ea10937b85fa8780aeddb7f97cea8c499",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "603923ba6adc1643edbabc4cee352ebb267d682cc16dec7c4b359cb1c74829c5",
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
            "9e29260c10bec916981cfdcc878ba06a0797a32965ccb23760476ea4bf26c139",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "0637ddc7383c0695b7dae7ffa3e718a201f1878dc3265751eec4a37dad7a5b72",
        ),
        (
            "feOrder",
            "d9e9661d2162efe6e869dd7b14bc54b6fb15b4775b7af1cf84621a19f5b1da45",
        ),
        (
            "textX",
            "64f5bf0bdf49bf130535318e5e885d09562d2e39d7d87bd45a10f80ac746aef0",
        ),
        (
            "textY",
            "9086ab50d2a846b5834b7a42401cf2294f9608837c7a176af8d916860228773c",
        ),
        (
            "textDx",
            "19f08386dfe7dcdfe83ce0c4c2ae6012bf7e921f8bf9a615a6b104394e7fa7ad",
        ),
        (
            "textDy",
            "f4c77870b34a7d13fdfe04f878d9b0d668b195d5869f8bb3ab535f3a83a3e687",
        ),
    ];
    let lights = [
        (
            "lightX",
            "d0347f77e90bc5a978f6a2bf6b97dc15f48c88c90069c1e27f77bcfd98f87ad8",
        ),
        (
            "lightY",
            "82cd988d8427f969a0a584b3420bea6b82a712c93deca38bb9f44f02407f3b72",
        ),
        (
            "lightZ",
            "bec93463e77669a3b48182cbb8a06726e77d554ff464754370990d8ee61ab00b",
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
