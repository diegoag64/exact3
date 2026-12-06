use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "b792ce5c5772715726d8da782c1332fc59fba0569f5cbd2daff84df1eb45e08b",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "8d67e51b031fd8cf5ca5722c44255451c9da9447ff79dc641f9b19b2aa1d2c62",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "545d7e5d360677163d14730e5bcc0516a213137b269e226ec9a0fec051ca7cae",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "09a89e73be646f3d600987650a549eb1647ad1a100f671dd29595d3594b8d7f4",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "e1c288057bc98a270b71c3fe8cbe312f007425fbc211f468831da00b94d52cc9",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "13d525c950c6a285888d70bfd0691cdf28bc1362856766b5f937ef8fa535f7e7",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "047a6da35672a8e8d08679df339205ce4b9931f82974ed4fea3be985e2a4f9b2",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "6711c5d80fbb1629b5505e650d5f930cb96a60b66eaffc4d5b3e671cf7064820",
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
            "38acc46f67dc203e9de50359aef422cd25a312e2b61af60a17767268530e5cc8",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "eb9545fabb5917376dec72a5dcc96090212345421b23545d55cebc163e81d8b6",
        ),
        (
            "feOrder",
            "6850ebbf7ac52dcc661a51c76e9f059e2943303051e8380f81782c3878cc0fa0",
        ),
        (
            "textX",
            "d6ac4c07c258711b8c3479df002c4c9a905b3bef60108577abc01e789104a65c",
        ),
        (
            "textY",
            "5ab301cefe538c0bc7c430afbbd41395a615fcb2fb7125b32894e268404e8c7c",
        ),
        (
            "textDx",
            "dc4da3a71e6c9b3c3ed9696b69d88a4fd57f16bd7113d46f5646663d6c08b61d",
        ),
        (
            "textDy",
            "4e853a5add7072f07382f365d580d7e54fe62bbc9a98b6e008fc812926737719",
        ),
    ];
    let lights = [
        (
            "lightX",
            "85910db3ae92b684bc2694a88ba6defdb265193c484ff0a8e31e1e06776fffa7",
        ),
        (
            "lightY",
            "cd2f97c3a35b1694c0576a6d6f0403f08d9783f969205d88d3109f3822c4265d",
        ),
        (
            "lightZ",
            "3a89ce53f65d2b633e54767d0d9b470c75f133892f628230267d37e51ee3890e",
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
