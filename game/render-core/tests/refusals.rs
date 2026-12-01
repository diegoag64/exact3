//! What the renderer refuses, and that each refusal names its fix.

use crate::common;

use common::*;
use exact_game_2d::Sprite;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;

/// A producer that registers what a test tells it to, writes one record for each
/// sprite that changed, and draws the batch a test gives it.
#[derive(Clone)]
struct Double {
    name: &'static str,
    /// The payload size it registers, and the size it writes.
    payload: (usize, usize),
    pipeline: bool,
    clip: u32,
    /// Changes the batch it draws: its range, its base vertex, and the pipeline
    /// it names (0 reads two floats, 1 reads three, 2 is depth-only, 3 samples
    /// the texture `shade`).
    batch: (Option<(u32, u32)>, i32, usize),
    /// The vertex of its quad from which each sync rewrites two.
    rewrite: Option<u32>,
    /// What it registered.
    quad: Option<GeometryId>,
    pipelines: Vec<PipelineId>,
}

const DOUBLE: Double = Double {
    name: "double",
    payload: (4, 4),
    pipeline: true,
    clip: 0,
    batch: (None, 0, 0),
    rewrite: None,
    quad: None,
    pipelines: Vec::new(),
};

impl Producer for Double {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name(self.name);
        r.look::<Sprite>();
        r.payload(self.payload.0);
        if self.pipeline {
            let flat = [VertexFormat::Float32x2];
            self.quad = Some(r.geometry(&flat, quad(1.0), None));
            let colour = |layout| Pipeline::new(Role::Color, "vertex", layout).fragment("fragment");
            self.pipelines = vec![
                r.pipeline(colour(&flat)),
                r.pipeline(colour(&[VertexFormat::Float32x3])),
                r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &flat)),
                r.pipeline(colour(&flat).samples(0, "shade", Sampled::Depth)),
            ];
        }
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in changes.of::<Sprite>() {
            let payload = out.payload(&vec![0; self.payload.1]);
            out.set(owner, 0, Draw::new(0).payload(payload).clip(self.clip));
        }
        if let (Some(first), Some(quad)) = (self.rewrite, self.quad) {
            out.vertices(quad, first, &REWRITTEN);
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (range, base, pipeline) = self.batch;
        let quad = self.quad.expect("a registered double");
        let mut batch = Batch::new(self.pipelines[pipeline], quad).base_vertex(base);
        if let Some((first, count)) = range {
            batch = batch.range(first, count);
        }
        pass.draw(batch);
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

/// Two vertices of two floats each, both (9, 9).
const REWRITTEN: [u8; 16] = [0, 0, 16, 65, 0, 0, 16, 65, 0, 0, 16, 65, 0, 0, 16, 65];

/// A renderer with one double, synced with the stage after a tick, and a view.
fn synced(double: Double) -> (Sim, View, Renderer) {
    let (mut sim, mut view) = (stage(2), view(256, 256));
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(double);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    (sim, view, renderer)
}

/// A frame of a double that draws the batch given.
fn batch(batch: (Option<(u32, u32)>, i32, usize)) {
    let (sim, view, mut renderer) = synced(Double { batch, ..DOUBLE });
    renderer.frame(&sim, &view, 1.0, target(0, 1));
}

#[test]
fn a_double_that_registers_what_it_writes_is_accepted() {
    let (sim, view, mut renderer) = synced(DOUBLE);
    assert_eq!(renderer.counters().records_written, 2);
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
    Host::new(&[[256, 256]]).submit(&frame).unwrap();
    // A batch of a range with a base vertex inside the quad is accepted too.
    batch((Some((0, 3)), 3, 0));
}

#[test]
#[should_panic(expected = "add it when the renderer is made")]
fn a_producer_added_after_the_first_sync_is_refused() {
    synced(DOUBLE).2.add(exact_game_drift::sprites());
}

#[test]
#[should_panic(expected = "call `Registrar::name`")]
fn a_producer_with_no_name_is_refused() {
    synced(Double { name: "", ..DOUBLE });
}

#[test]
#[should_panic(expected = "register a pipeline for a role")]
fn a_producer_that_takes_part_in_no_pass_is_refused() {
    let pipeline = false;
    synced(Double { pipeline, ..DOUBLE });
}

#[test]
#[should_panic(expected = "it is a multiple of four")]
fn a_payload_record_of_six_bytes_is_refused() {
    let payload = (6, 6);
    synced(Double { payload, ..DOUBLE });
}

#[test]
#[should_panic(expected = "which `sprites` already draws: one producer draws a look")]
fn a_look_two_producers_declare_is_refused() {
    let mut renderer = renderer(None);
    renderer.add(DOUBLE);
}

#[test]
#[should_panic(expected = "register the size it writes")]
fn a_payload_record_of_another_size_than_registered_is_refused() {
    let payload = (4, 8);
    synced(Double { payload, ..DOUBLE });
}

#[test]
#[should_panic(expected = "there is no clip table yet: leave `Draw::clip` zero")]
fn a_record_with_a_clip_is_refused() {
    synced(Double { clip: 1, ..DOUBLE });
}

/// A producer rewrites a range of the vertices it registered: the next frame
/// writes those vertices into the geometry's buffer, and nothing else of it.
#[test]
fn a_rewritten_range_of_vertices_is_what_the_next_frame_writes_of_its_geometry() {
    use exact_gpu_device::Command;
    let rewrite = Some(2);
    let (mut sim, mut view, mut renderer) = synced(Double { rewrite, ..DOUBLE });
    let mut host = Host::new(&[[256, 256]]);
    let first = renderer.frame(&sim, &view, 1.0, target(0, 1));
    host.submit(&first).unwrap();
    let bound = first.commands.iter().find_map(|command| match command {
        Command::SetVertexBuffer(0, buffer, ..) => Some(*buffer),
        _ => None,
    });
    let quad = bound.expect("the first frame draws the quad");
    // A sprite changes, so the double syncs again and rewrites its two vertices.
    direct(&mut sim, 0, |actor| actor.lit = 1);
    let before = renderer.counters().bytes_uploaded;
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    // One record of 20 bytes, one payload of 4, and two vertices of 8.
    assert_eq!(renderer.counters().bytes_uploaded - before, 20 + 4 + 16);
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
    host.submit(&frame).unwrap();
    let written = frame.commands.iter().filter_map(|command| match command {
        Command::WriteBuffer {
            buffer,
            offset,
            bytes,
        } if *buffer == quad => Some((*offset, bytes.offset as usize, bytes.length as usize)),
        _ => None,
    });
    let written: Vec<_> = written.collect();
    assert_eq!(written.len(), 1, "the geometry is written {written:?}");
    let (offset, at, length) = written[0];
    assert_eq!(
        (offset, &frame.bytes[at..at + length]),
        (16, &REWRITTEN[..])
    );
}

#[test]
#[should_panic(expected = "write whole vertices inside the geometry registered")]
fn a_rewrite_past_the_end_of_its_geometry_is_refused() {
    let rewrite = Some(5);
    synced(Double { rewrite, ..DOUBLE });
}

// A batch is checked against what its producer registered.

#[test]
#[should_panic(expected = "draw a range inside the geometry registered")]
fn a_batch_past_the_end_of_its_geometry_is_refused() {
    batch((Some((3, 6)), 0, 0));
}

#[test]
#[should_panic(expected = "draw a range inside the geometry registered")]
fn a_batch_whose_base_vertex_leaves_its_geometry_is_refused() {
    batch((Some((0, 3)), 4, 0));
}

#[test]
#[should_panic(expected = "register the pipeline with the geometry's layout")]
fn a_batch_of_geometry_its_pipeline_does_not_read_is_refused() {
    batch((None, 0, 1));
}

#[test]
#[should_panic(expected = "draw a pipeline registered for the pass's role")]
fn a_batch_through_a_pipeline_of_another_role_is_refused() {
    batch((None, 0, 2));
}

#[test]
#[should_panic(expected = "add it to the pass (`ScheduledPass::reads`)")]
fn a_batch_that_samples_a_texture_its_pass_does_not_read_is_refused() {
    batch((None, 0, 3));
}

/// A colour pass into a texture the schedule names, and a pass that reads it,
/// are frames a device accepts: the first draws into the texture against a depth
/// buffer of its size, and the second declares that it reads it.
#[test]
fn a_colour_pass_into_a_named_texture_and_a_pass_that_reads_it_are_accepted() {
    use exact_gpu_device::Command;
    let (sim, view, mut renderer) = drawn();
    let inset = PassTarget::Color("inset", [64, 64]);
    let schedule = [
        ScheduledPass::color().target(inset),
        ScheduledPass::color().reads(&["inset"]),
    ];
    let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
    Host::new(&[[256, 256]]).submit(&frame).unwrap();
    let passes = frame.commands.iter().filter_map(|command| match command {
        Command::BeginRenderPass(pass) => Some((pass.colors.len(), pass.reads.len())),
        _ => None,
    });
    // The sprites' atlas is read in both; the second reads the inset as well.
    assert_eq!(passes.collect::<Vec<_>>(), [(1, 1), (1, 2)]);
}

/// A frame of sprites through a schedule.
fn scheduled(passes: &[ScheduledPass]) {
    let (sim, view, mut renderer) = drawn();
    renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), passes);
}

#[test]
#[should_panic(expected = "put a pass into it before this one")]
fn a_pass_that_reads_a_texture_no_pass_drew_is_refused() {
    scheduled(&[ScheduledPass::color().reads(&["shade"])]);
}

#[test]
#[should_panic(expected = "read a texture an earlier pass drew")]
fn a_pass_that_reads_the_texture_it_draws_into_is_refused() {
    let shade = PassTarget::Depth("shade", [64, 64]);
    let depth = ScheduledPass::depth_only().target(shade);
    scheduled(&[depth, depth.reads(&["shade"])]);
}

#[test]
#[should_panic(expected = "give it a colour target, or make it depth-only")]
fn a_colour_pass_into_a_depth_texture_is_refused() {
    scheduled(&[ScheduledPass::color().target(PassTarget::Depth("shade", [64, 64]))]);
}

#[test]
#[should_panic(expected = "a pass reads at most 4")]
fn a_pass_that_reads_five_textures_is_refused() {
    scheduled(&[ScheduledPass::color().reads(&["a", "b", "c", "d", "e"])]);
}

/// A stage, a view of it and a renderer of sprites that has read both.
fn drawn() -> (Sim, View, Renderer) {
    let (mut sim, mut view) = (stage(2), view(256, 256));
    let mut renderer = renderer(None);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    (sim, view, renderer)
}

#[test]
#[should_panic(expected = "it is between the last two ticks, in 0..=1")]
fn a_frame_at_a_phase_past_the_later_tick_is_refused() {
    let (sim, view, mut renderer) = drawn();
    renderer.frame(&sim, &view, 1.5, target(0, 1));
}

#[test]
#[should_panic(expected = "call `Renderer::sync` after each present")]
fn a_frame_of_a_simulation_that_presented_unread_is_refused() {
    let (mut sim, view, mut renderer) = drawn();
    sim.advance(1, &Settings::default());
    renderer.frame(&sim, &view, 1.0, target(0, 1));
}

#[test]
#[should_panic(expected = "call `Renderer::sync` after each present")]
fn a_report_of_a_simulation_that_presented_unread_is_refused() {
    let (mut sim, view, renderer) = drawn();
    sim.advance(1, &Settings::default());
    renderer.report(&sim, &view, 1.0);
}

#[test]
#[should_panic(
    expected = "pass it to `Renderer::advance`, or to `Renderer::sync` after `Sim::view`"
)]
fn a_view_the_renderer_never_read_is_refused() {
    let (sim, _, renderer) = drawn();
    renderer.report(&sim, &view_of(7, 256, 256), 1.0);
}

#[test]
#[should_panic(
    expected = "pass it to `Renderer::advance`, or to `Renderer::sync` after `Sim::view`"
)]
fn a_view_that_ran_since_the_renderer_read_it_is_refused() {
    let (sim, mut view, mut renderer) = drawn();
    sim.view(&mut view, &Settings::default());
    renderer.frame(&sim, &view, 1.0, target(0, 1));
}

#[test]
#[should_panic(expected = "a view that is drawn has a size")]
fn a_view_of_no_size_is_refused() {
    let (mut sim, mut renderer) = (stage(2), renderer(None));
    let mut view = view(0, 256);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    renderer.wants_frame(&sim, &view);
}

/// A game whose view sets no camera.
struct Blind;

impl Game for Blind {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(exact_game_render_core::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

#[test]
#[should_panic(expected = "set one in the game's `view`")]
fn a_view_with_no_camera_is_refused() {
    let mut sim = Sim::new::<Blind>((), 1, Identity::default()).unwrap();
    let (mut view, mut renderer) = (view(256, 256), renderer(None));
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    renderer.wants_frame(&sim, &view);
}
