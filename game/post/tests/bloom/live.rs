//! Live device storage of a bloom chain over an ordinary chain of the same length.
use super::patch;

use exact_game_core::{Settings, Size};
use exact_gpu_device::{Command, Format, Frame, Handle, Kind, PresentTarget, TextureDesc};
use std::collections::BTreeMap;

#[derive(Default, Clone)]
struct Live(BTreeMap<(u32, u32), u64>);

impl Live {
    fn apply(&mut self, frame: &Frame) -> u64 {
        for cmd in &frame.commands {
            match cmd {
                Command::CreateTexture(id, d) | Command::CreateMipTexture(id, d, _) => {
                    let levels = match cmd {
                        Command::CreateMipTexture(_, _, n) => *n,
                        _ => 1,
                    };
                    let bytes = texture_bytes(d, levels);
                    assert!(self.0.insert((id.index, id.generation), bytes).is_none());
                }
                Command::Destroy(Kind::Texture, id) => {
                    self.0
                        .remove(&(id.index, id.generation))
                        .expect("destroy a live texture");
                }
                _ => {}
            }
        }
        self.0.values().sum()
    }
}

fn texture_bytes(d: &TextureDesc, levels: u32) -> u64 {
    let texel = match d.format {
        Format::Rgba16Float => 8,
        Format::R8Unorm => 1,
        Format::Rgba8Unorm
        | Format::Rgba8UnormSrgb
        | Format::Bgra8Unorm
        | Format::Bgra8UnormSrgb
        | Format::Depth32Float => 4,
    };
    (0..levels)
        .map(|n| {
            let side = |s: u32| u64::from((s >> n).max(1));
            side(d.size.width)
                * side(d.size.height)
                * u64::from(d.layers.max(1))
                * texel
                * match d.samples {
                    exact_gpu_device::SampleCount::One => 1,
                    #[cfg(not(target_arch = "wasm32"))]
                    exact_gpu_device::SampleCount::Two => 2,
                    exact_gpu_device::SampleCount::Four => 4,
                }
        })
        .sum()
}

#[test]
fn live_bytes_follow_resize_and_removal() {
    let size = [1280, 720];
    let chain = |order| {
        let (mut sim, mut view, mut renderer) = patch::prepare(size, 4., order, -2., order == 1);
        move |[w, h]: [u32; 2], order| {
            patch::change(&mut sim, 4., order);
            view.resize(
                Size {
                    width: w as f32,
                    height: h as f32,
                },
                1.,
            );
            renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
            renderer.frame(
                &sim,
                &view,
                1.,
                PresentTarget::SharedTexture(Handle::new(0, 1)),
            )
        }
    };
    let (mut bloom, mut ordinary) = (chain(1), chain(8));
    let (mut live, mut baseline) = (Live::default(), Live::default());
    for size in [size, [2560, 1440], [375, 667], [17, 9], [1, 1], size] {
        let frame = bloom(size, 1);
        let reference = baseline.apply(&ordinary(size, 8));
        let full = u64::from(size[0]) * u64::from(size[1]) * 8;
        let within = |total: u64| total >= reference && (total - reference) * 100 <= full * 34;
        #[cfg(debug_assertions)]
        if size == [375, 667] {
            let old = live.clone();
            let mut extra = frame.clone();
            let desc = frame
                .commands
                .iter()
                .find_map(|c| match c {
                    Command::CreateTexture(_, d)
                        if d.size.width == size[0] && d.format == Format::Rgba16Float =>
                    {
                        Some(d.clone())
                    }
                    _ => None,
                })
                .unwrap();
            extra
                .commands
                .push(Command::CreateTexture(Handle::new(u32::MAX - 1, 1), desc));
            assert!(!within(old.clone().apply(&extra)));
            let mut leak = frame.clone();
            let half_level = *old
                .0
                .iter()
                .find(|(_, bytes)| **bytes == 1280 * 720 * 8)
                .expect("previous half-size float texture")
                .0;
            let at = leak.commands.iter().position(|c| matches!(c, Command::Destroy(Kind::Texture,id) if (id.index,id.generation) == half_level)).unwrap();
            leak.commands.remove(at);
            assert!(!within(old.clone().apply(&leak)));
        }
        let total = live.apply(&frame);
        println!(
            "{size:?}: {total} live, {reference} ordinary, {} bloom",
            total as i64 - reference as i64
        );
        assert!(within(total));
    }
    let after = live.apply(&bloom(size, 0));
    let mut fresh = Live::default();
    let expected = fresh.apply(&chain(0)(size, 0));
    assert_eq!(
        after, expected,
        "removing Bloom leaves the other effect drawing with its ordinary targets"
    );
}
