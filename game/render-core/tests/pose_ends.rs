//! A pose the shader draws at phase 0 and at phase 1 is the earlier and the later
//! tick's pose exactly, translation and scale, as the CPU's pose between two ticks
//! is: the prelude mixes them by the number mix's own text. Drawn on this machine's
//! GPU; where it has no adapter, the test reports itself not run.
#![cfg(not(target_arch = "wasm32"))]

use crate::common;

use common::device::*;
use common::*;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::{Capabilities, VertexFormat};

/// The shader's text: each instance writes its pose's translation and scale, six
/// words, as the first six pixels of its row, a word's bytes a pixel's channels.
/// `POSE` is the function that gives the pose.
const WORDS: &str = r#"struct PoseWords {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) translation: vec3u,
    @location(1) @interpolate(flat) scale: vec3u,
    @location(2) @interpolate(flat) row: u32,
}
@vertex
fn words_vertex(@location(0) corner: vec2f, @builtin(instance_index) instance: u32) -> PoseWords {
    let pose = POSE(exact_record(instance).pose);
    var out: PoseWords;
    out.position = vec4f(corner, 0.5, 1.0);
    out.translation = bitcast<vec3u>(pose.translation);
    out.scale = bitcast<vec3u>(pose.scale);
    out.row = instance;
    return out;
}
@fragment
fn words_fragment(in: PoseWords) -> @location(0) vec4f {
    let at = vec2u(in.position.xy);
    if (at.y != in.row || at.x >= 6u) {
        discard;
    }
    var word = in.translation[min(at.x, 2u)];
    if (at.x >= 3u) {
        word = in.scale[at.x - 3u];
    }
    let bytes = vec4u(word & 255u, (word >> 8u) & 255u, (word >> 16u) & 255u, word >> 24u);
    return vec4f(bytes) / 255.0;
}
"#;

/// The seeded failure: the pose mixed as `a + (b − a)·t`, as the prelude once did.
const OLD_MIX: &str = r#"fn old_pose(slot: u32) -> ExactPose {
    var index = slot;
    if (slot >= 0x80000000u) {
        index = exact_globals.instance_base + (slot & 0x7fffffffu);
    }
    let i = index * 10u;
    let phase = exact_globals.phase;
    let t0 = vec3f(exact_pose_before[i], exact_pose_before[i + 1u], exact_pose_before[i + 2u]);
    let t1 = vec3f(exact_pose_now[i], exact_pose_now[i + 1u], exact_pose_now[i + 2u]);
    let s0 = vec3f(exact_pose_before[i + 7u], exact_pose_before[i + 8u], exact_pose_before[i + 9u]);
    let s1 = vec3f(exact_pose_now[i + 7u], exact_pose_now[i + 8u], exact_pose_now[i + 9u]);
    var pose: ExactPose;
    pose.translation = t0 + (t1 - t0) * phase;
    pose.scale = s0 + (s1 - s0) * phase;
    return pose;
}
"#;

/// Draws each [`Ring`] as a triangle over the whole target that writes its pose's
/// words in its own row.
struct PoseWords {
    old: bool,
    drawn: Option<(PipelineId, GeometryId)>,
}

impl Producer for PoseWords {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("pose words");
        r.look::<Ring>();
        r.shader(match self.old {
            false => WORDS.replace("POSE", "exact_pose"),
            true => format!("{OLD_MIX}{}", WORDS.replace("POSE", "old_pose")),
        });
        let layout = [VertexFormat::Float32x2];
        let corners = [[-1.0f32, -1.0], [3.0, -1.0], [-1.0, 3.0]];
        let bytes = corners.iter().flatten().flat_map(|f| f.to_le_bytes());
        let whole = r.geometry(&layout, bytes.collect(), None);
        let pipeline = Pipeline::new(Role::Color, "words_vertex", &layout);
        self.drawn = Some((r.pipeline(pipeline.fragment("words_fragment")), whole));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, ring) in changes.of::<Ring>() {
            match ring {
                None => drop(out.remove(owner, 0)),
                Some(_) => out.set(owner, 0, Draw::new(0)),
            }
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipeline, whole) = self.drawn.expect("a registered producer");
        pass.draw(Batch::new(pipeline, whole));
    }

    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

/// Each actor's pose at the earlier tick and the later: ordinary values, and ends
/// whose difference rounds away the nearer one (1e8 to 1) or overflows (−3e38 to
/// 3e38).
fn ticks() -> [(Pose, Pose); 3] {
    let pose = |t: [f32; 3], s: [f32; 3]| Pose {
        translation: Vec3::new(t[0], t[1], t[2]),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(s[0], s[1], s[2]),
    };
    [
        (
            pose([1.5, -2.25, 0.75], [1.0, 1.0, 1.0]),
            pose([2.0, -2.5, 1.0], [1.5, 2.0, 0.5]),
        ),
        (
            pose([1e8, -1e8, 1.0], [1e8, 1.0, 3.0]),
            pose([1.0, 1.0, 1e8], [1.0, 1e8, 1e-8]),
        ),
        (
            pose([-3e38, 3e38, 0.5], [3e38, 1.0, 2.0]),
            pose([3e38, -3e38, -0.5], [-3e38, 2e38, 1.0]),
        ),
    ]
}

/// A pose's translation and scale as the words the shader writes.
fn words(pose: Pose) -> [u32; 6] {
    let (t, s) = (pose.translation, pose.scale);
    [t.x, t.y, t.z, s.x, s.y, s.z].map(f32::to_bits)
}

/// Draws the actors' poses at phases 0 and 1 and reads back each row's words.
fn drawn_ends(test: &str, old: bool) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    let size = [64, 8];
    attach(&mut device, 0, size)?;
    let poses = ticks();
    let (mut sim, mut view) = (stage(poses.len() as u32), view(size[0], size[1]));
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(PoseWords { old, drawn: None });
    let placed = |sim: &mut Sim, later: bool| {
        for (index, (before, now)) in poses.iter().enumerate() {
            let entity = actor(sim, index as u32);
            let pose = if later { *now } else { *before };
            sim.edit(|w| {
                w.require_mut::<Transform>(entity).0 = pose;
                w.require_mut::<Actor>(entity).lit = 1;
            });
        }
    };
    placed(&mut sim, false);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    placed(&mut sim, true);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    for (phase, later) in [(0.0, false), (1.0, true)] {
        let read = draw(
            &mut device,
            renderer.frame(&sim, &view, phase, target(0, 1)),
            0,
        )?;
        let row = |y: usize| {
            let pixel = |x: usize| u32::from_le_bytes(read[y * size[0] as usize + x]);
            [0, 1, 2, 3, 4, 5].map(pixel)
        };
        let mut drawn: Vec<[u32; 6]> = (0..poses.len()).map(row).collect();
        let mut want: Vec<[u32; 6]> = poses
            .iter()
            .map(|(before, now)| words(if later { *now } else { *before }))
            .collect();
        drawn.sort();
        want.sort();
        let shown = |rows: &[[u32; 6]]| {
            let floats = |r: &[u32; 6]| r.map(f32::from_bits);
            rows.iter().map(floats).collect::<Vec<_>>()
        };
        ensure!(
            drawn == want,
            "at phase {phase} the shader draws {:?} where the ticks' poses are {:?}",
            shown(&drawn),
            shown(&want)
        );
    }
    Ok(())
}

#[test]
fn a_pose_drawn_at_phase_0_and_1_is_its_ticks_pose_exactly() {
    let test = "a_pose_drawn_at_phase_0_and_1_is_its_ticks_pose_exactly";
    drawn_ends(test, false).unwrap();
}

#[test]
fn seeded_a_pose_mixed_as_a_plus_the_difference_times_phase_is_refused() {
    let test = "seeded_a_pose_mixed_as_a_plus_the_difference_times_phase_is_refused";
    if open(test).is_some() {
        refused(drawn_ends(test, true), "at phase 0 the shader draws");
    }
}
