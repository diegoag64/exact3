//! The encoded native garden retains its pins through the page's setup and replay.
#[path = "../examples/frame/replay.rs"]
mod replay;
#[path = "../examples/frame/setup.rs"]
mod setup;
mod support;

use exact_game_core::{authoring::describe, data, ViewId};
use exact_game_plant_life::{tuning::Tuning, Drawn};
use std::io::Write;
use std::process::{Command, Stdio};

fn digest(bytes: &[u8]) -> String {
    let mut child = Command::new("bun")
        .args(["-e", "const bytes = await Bun.stdin.arrayBuffer(); console.log(Bun.CryptoHasher.hash('sha256', bytes, 'hex'));"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("Bun hashes the encoded frame");
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn holds(bytes: &[u8]) -> Result<(), String> {
    let found = digest(bytes);
    let pin = include_str!("fixtures/native-grown.sha256").trim();
    if found == pin {
        Ok(())
    } else {
        Err(format!("grown frame {found} differs from {pin}"))
    }
}

#[test]
fn native_grown_frame_holds_its_pin() {
    let started = std::time::Instant::now();
    let baked = support::art::baked();
    let desc =
        exact_game_scene_text::Desc::read(&describe::<Drawn, Tuning>().unwrap().export()).unwrap();
    let verdict = exact_game_scene_text::check(
        &desc,
        &[(
            "picture.scene".into(),
            include_str!("../looks/picture.scene").into(),
        )],
    );
    assert!(verdict.diagnostics.is_empty());
    let looks = data::encode(&exact_game_scene_text::look_part(&desc, &verdict).unwrap());
    let mut s = setup::start(
        |name| match name {
            "facts" => baked.facts.clone(),
            "catalogue" => baked.catalogue.clone(),
            _ => {
                let digest =
                    u64::from_str_radix(name.strip_prefix("records/").unwrap(), 16).unwrap();
                baked
                    .records
                    .iter()
                    .find(|(d, _)| *d == digest)
                    .unwrap()
                    .1
                    .clone()
            }
        },
        Some(&looks),
        [928.0, 800.0, 1.0],
    );
    s.frame(ViewId(0), 1.0).expect("the first frame");
    s.resize(ViewId(0), [913.0, 800.0], 1.0).unwrap();
    let opening = s.frame(ViewId(0), 1.0).expect("the opening frame").0;
    replay::grown(&mut s);
    let grown = s.frame(ViewId(0), 1.0).expect("the grown frame").0;
    holds(&exact_gpu_device::encode(&grown)).unwrap();
    #[cfg(debug_assertions)]
    {
        let error = holds(&exact_gpu_device::encode(&opening)).unwrap_err();
        println!("refused opening-frame substitution: {error}");
    }
    #[cfg(not(debug_assertions))]
    let _ = opening;
    println!("native grown setup and replay: {:?}", started.elapsed());
}
