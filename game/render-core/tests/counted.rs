//! Synthetic records hold the counted-draw seam without a particle kind.
use crate::common;
use common::*;
use exact_game_render_core::*;
use exact_gpu_device::{Capabilities, Command, Frame, Span};

struct Counted {
    batch: Option<Batch>,
    count: u32,
    seed: bool,
    invalid: u8,
    lit: bool,
}
impl Producer for Counted {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("counted seam");
        r.look::<Ring>();
        r.shader(SHADER);
        if self.lit {
            r.lit();
        }
        let layout = [VertexFormat::Float32x2];
        let geometry = r.geometry(&layout, quad(0.125), None);
        let desc = Pipeline::new(Role::Color, "plain", &layout).fragment("colour");
        let plain = if self.invalid == 4 {
            r.pipeline(desc)
        } else {
            r.scene_pipeline(desc)
        };
        let mut counted_desc = Pipeline::new(
            Role::Color,
            "counted",
            if self.invalid == 1 { &layout } else { &[] },
        )
        .fragment("colour")
        .procedural();
        if self.invalid == 4 {
            counted_desc = counted_desc.samples(0, "mask", Sampled::Color);
        }
        let counted = r.scene_pipeline(counted_desc);
        let mut batch = Batch::new(plain, geometry).counted(counted, 6);
        if self.invalid == 6 {
            batch = Batch::new(plain, geometry);
            batch.counted = Some((counted, 6));
        }
        if self.invalid == 3 {
            batch.counted = None;
        }
        if self.invalid == 2 {
            batch = batch.range(0, 3);
        }
        self.batch = Some(batch);
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in changes.of::<Ring>() {
            if value.is_none() {
                for part in 0..3 {
                    out.remove(owner, part);
                }
            } else {
                for part in 0..3 {
                    let draw = Draw::new(part as u64).words([part, 0]);
                    out.set(
                        owner,
                        part,
                        if part == 1 && self.invalid != 6 {
                            draw.count(if self.seed { 1 } else { self.count })
                        } else {
                            draw
                        },
                    );
                }
            }
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        pass.draw(self.batch.clone().unwrap());
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

const SHADER: &str = r#"
@vertex fn plain(@location(0) p: vec2f, @builtin(instance_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(p + vec2f(f32(exact_record(i).word0) - 1.0, 0.0), 0.5, 1.0);
}
@vertex fn counted(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> @builtin(position) vec4f {
    let corners = array<vec2f, 6>(vec2f(-1,-1), vec2f(1,-1), vec2f(1,1), vec2f(-1,-1), vec2f(1,1), vec2f(-1,1));
    let x = f32(v / 6u) * 0.25 - 0.375;
    return vec4f(corners[v % 6u] * 0.125 + vec2f(x, f32(exact_record(i).word0) * 0.0), 0.5, 1.0);
}
@fragment fn colour() -> @location(0) vec4f { return vec4f(1,0,1,1); }
"#;

fn frames(count: u32, seed: bool, invalid: u8) -> (Frame, Frame) {
    frames_in(count, seed, invalid, false)
}

fn frames_in(count: u32, seed: bool, invalid: u8, lit: bool) -> (Frame, Frame) {
    let mut sim = stage(1);
    direct(&mut sim, 0, |a| a.lit = 1);
    let mut view = view(64, 64);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Counted {
        batch: None,
        count,
        seed,
        invalid,
        lit,
    });
    #[cfg(debug_assertions)]
    if seed && invalid == 4 {
        r.inject(RenderFault::ValidateDeclinedCount);
    }
    advance(&mut r, &mut sim, &mut [&mut view], 0);
    let schedule = if invalid == 4 {
        vec![ScheduledPass::color().encoded_only()]
    } else if lit {
        vec![
            ScheduledPass::color().target(PassTarget::Linear("scene", [64, 64])),
            ScheduledPass::color().encoded_only(),
        ]
    } else {
        SCHEDULE.to_vec()
    };
    let first = r.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
    let steady = r.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
    (first, steady)
}

fn law(seed: bool) -> Check {
    for n in [64, 16_384] {
        let (first, steady) = frames(n, seed, 0);
        let mut host = Host::new(&[[64, 64]]);
        host.submit(&first)?;
        host.submit(&steady)?;
        let draws: Vec<_> = steady
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::Draw(v, i) => Some((v.clone(), i.clone())),
                _ => None,
            })
            .collect();
        ensure!(
            draws
                == vec![
                    (Span { start: 0, end: 6 }, Span { start: 0, end: 1 }),
                    (
                        Span {
                            start: 0,
                            end: n * 6
                        },
                        Span { start: 1, end: 2 }
                    ),
                    (Span { start: 0, end: 6 }, Span { start: 2, end: 3 }),
                ],
            "counted vertices and neighboring commands"
        );
        let switches = steady
            .commands
            .iter()
            .filter(|c| matches!(c, Command::SetPipeline(_)))
            .count();
        ensure!(
            switches == 3 && written(&steady) == GLOBALS,
            "two switches and no upload"
        );
        eprintln!(
            "count={n}: draws={} pipelines={switches} extra upload=0",
            draws.len()
        );
    }
    Ok(())
}

#[test]
fn counted_draws_preserve_neighbors_and_upload_nothing() {
    law(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_ignored_count_is_refused() {
    refused(law(true), "counted vertices");
}
#[test]
#[should_panic(expected = "counted")]
fn counted_layout_is_refused() {
    frames(4, false, 1);
}
#[test]
#[should_panic(expected = "counted")]
fn counted_range_is_refused() {
    frames(4, false, 2);
}

#[test]
fn counted_pipeline_selects_its_linear_variant() {
    let (first, steady) = frames_in(4, false, 0, true);
    let mut host = Host::new(&[[64, 64]]);
    host.submit(&first).unwrap();
    host.submit(&steady).unwrap();
    assert_eq!(
        steady
            .commands
            .iter()
            .filter(|c| matches!(c, Command::Draw(..)))
            .count(),
        3
    );
    assert!(steady
        .commands
        .iter()
        .any(|c| matches!(c, Command::Draw(v, _) if v.end == 24)));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "native device readback"]
fn slow_counted_device() {
    let mut d = common::device::open("counted seam").expect("a native adapter");
    common::device::attach(&mut d, 0, [64, 64]).unwrap();
    let (first, _) = frames(4, false, 0);
    let pixels = common::device::draw(&mut d, first, 0).unwrap();
    for x in [20, 28, 36, 44] {
        assert_eq!(pixels[32 * 64 + x], MAGENTA, "each counted quad draws");
    }
    drop(d);
    let mut d = common::device::open("linear counted seam").expect("a native adapter");
    common::device::attach(&mut d, 0, [64, 64]).unwrap();
    let (linear, _) = frames_in(4, false, 0, true);
    common::device::draw(&mut d, linear, 0).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "records the browser readback fixture"]
fn record_counted_page() {
    record_page(false);
}

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[test]
#[ignore = "records a seeded browser readback fixture"]
fn record_seeded_counted_page() {
    record_page(true);
}

#[cfg(not(target_arch = "wasm32"))]
fn record_page(seed: bool) {
    let dir =
        std::env::var("COUNTED_FIXTURE").expect("set COUNTED_FIXTURE to a temporary directory");
    let mut dir = std::path::PathBuf::from(dir);
    if seed {
        // Both ignored exporters can run together with the same fixture directory.
        dir.push("seeded");
        std::fs::create_dir_all(&dir).unwrap();
    }
    let (first, _) = frames(4, seed, 0);
    for (name, frame) in [
        ("target", make_target(0, 1, [64, 64])),
        ("counted", common::device::reading(first, 0, 1)),
    ] {
        std::fs::write(
            dir.join(format!("{name}.frame")),
            exact_gpu_device::encode(&frame),
        )
        .unwrap();
    }
}

#[test]
#[should_panic(expected = ".counted(")]
fn counted_record_without_pipeline_is_refused() {
    frames(4, false, 3);
}
#[test]
#[should_panic(expected = "counted vertices")]
fn counted_product_past_u32_is_refused() {
    frames(u32::MAX, false, 0);
}
#[test]
fn empty_stream_keeps_its_record_and_draws_zero_vertices() {
    let (_, frame) = frames(0, false, 0);
    assert!(frame
        .commands
        .iter()
        .any(|c| matches!(c, Command::Draw(v, i) if v.end == 0 && i.start == 1 && i.end == 2)));
}
#[test]
fn declined_counted_pipeline_keeps_ordinary_spans() {
    let (first, steady) = frames_in(4, false, 4, true);
    let mut host = Host::new(&[[64, 64]]);
    host.submit(&first).unwrap();
    host.submit(&steady).unwrap();
    let draws: Vec<_> = steady
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::Draw(v, i) => Some((v.end, i.start, i.end)),
            _ => None,
        })
        .collect();
    assert_eq!(draws, [(6, 0, 1), (6, 2, 3)]);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "mask")]
fn seeded_declined_sample_validation_is_refused() {
    frames_in(4, true, 4, true);
}

#[test]
#[should_panic(expected = "Batch::counted")]
fn counted_pipeline_without_its_builder_is_refused() {
    frames(4, false, 6);
}
