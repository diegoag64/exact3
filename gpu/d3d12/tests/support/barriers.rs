//! The state tracker's barriers for the offscreen corpus, derived without a device from the
//! frames alone, against traces written by hand for the frames below and pinned for every
//! other frame (LLP 1187 D2, hazards and barriers). The corpus check in `parity.rs` holds the
//! executor's own derivation, over its native objects, to the same text frame by frame.
use super::*;
use crate::states::{self, Barrier, Catalog, Committed, Point, Res, Rule, State};
use windows::core::Interface;

/// What the tracker reads of a frame's objects, learned from the creation commands.
#[derive(Default)]
pub(super) struct Model {
    textures: BTreeMap<u32, (u32, u32)>,
    views: BTreeMap<u32, u32>,
    layouts: BTreeMap<u32, Vec<BindingLayout>>,
    groups: BTreeMap<u32, Vec<(Res, State)>>,
    pipeline_layouts: BTreeMap<u32, u32>,
    pipelines: BTreeMap<u32, (u32, u32)>,
}

impl Model {
    fn learn(&mut self, frame: &Frame) {
        for c in &frame.commands {
            match c {
                Command::CreateTexture(h, d) => {
                    self.textures.insert(h.index, (1, d.layers.max(1)));
                }
                Command::CreateMipTexture(h, d, levels) => {
                    self.textures.insert(h.index, (*levels, d.layers.max(1)));
                }
                Command::CreateTextureView(v, t) => {
                    self.views.insert(v.index, t.index);
                }
                Command::CreateBindGroupLayout(h, entries) => {
                    self.layouts.insert(h.index, entries.clone());
                }
                Command::CreatePipelineLayout(h, groups) => {
                    self.pipeline_layouts.insert(h.index, groups.len() as u32);
                }
                Command::CreateRenderPipeline(h, d) => {
                    let groups = self.pipeline_layouts[&d.layout.index];
                    self.pipelines
                        .insert(h.index, (groups, d.vertices.len() as u32));
                }
                Command::CreateBindGroup(h, layout, entries) => {
                    let layout = &self.layouts[&layout.index];
                    let reads = entries
                        .iter()
                        .filter_map(|e| {
                            let l = layout.iter().find(|l| l.binding == e.binding)?;
                            let state = states::binding(l.kind, l.visibility);
                            match e.resource {
                                BindingResource::Buffer(b, ..) => {
                                    Some((Res::Buffer(b.index), state))
                                }
                                BindingResource::Texture(v) => {
                                    Some((Res::Texture(self.views[&v.index]), state))
                                }
                                BindingResource::Sampler(_) => None,
                            }
                        })
                        .collect();
                    self.groups.insert(h.index, reads);
                }
                _ => {}
            }
        }
    }
}

impl Catalog for Model {
    fn subresources(&self, texture: u32) -> (u32, u32) {
        self.textures[&texture]
    }
    fn view(&self, view: u32) -> u32 {
        self.views[&view]
    }
    fn group(&self, group: u32) -> Vec<(Res, State)> {
        self.groups[&group].clone()
    }
    fn presents(&self, _: u32) -> bool {
        true
    }
    fn pipeline(&self, pipeline: u32) -> (u32, u32) {
        self.pipelines[&pipeline]
    }
}

fn state(s: State) -> String {
    if s == states::COMMON {
        return "COMMON".into();
    }
    let names = [
        (states::RENDER_TARGET, "RT"),
        (states::DEPTH_WRITE, "DW"),
        (states::COPY_DEST, "CD"),
        (states::RESOLVE_DEST, "RD"),
        (states::VERTEX_OR_CONSTANT, "VCB"),
        (states::INDEX, "IB"),
        (states::INDIRECT, "IA"),
        (states::NON_PIXEL, "NPSR"),
        (states::PIXEL, "PSR"),
        (states::COPY_SOURCE, "CS"),
        (states::RESOLVE_SOURCE, "RS"),
    ];
    let parts: Vec<_> = names
        .iter()
        .filter(|(bit, _)| s.0 & bit.0 != 0)
        .map(|(_, name)| *name)
        .collect();
    parts.join("|")
}

fn barrier(res: &str, sub: Option<u32>, before: State, after: State) -> String {
    let sub = sub.map_or(String::new(), |s| format!("/{s}"));
    format!("{res}{sub} {}>{}", state(before), state(after))
}

/// One line a transition point: `before 15: b0 CD>VCB, t0/2 COMMON>PSR`.
pub(super) fn text(batches: &[(Point, Vec<Barrier>)]) -> Vec<String> {
    batches
        .iter()
        .map(|(point, barriers)| {
            let point = match point {
                Point::Before(i) => format!("before {i}"),
                Point::Resolve(i) => format!("resolve {i}"),
                Point::Discard(i) => format!("discard {i}"),
                Point::End => "end".into(),
            };
            let barriers: Vec<_> = barriers
                .iter()
                .map(|b| {
                    let res = match b.res {
                        Res::Buffer(i) => format!("b{i}"),
                        Res::Texture(i) => format!("t{i}"),
                        Res::Surface(i) => format!("s{i}"),
                    };
                    barrier(&res, b.sub, b.before, b.after)
                })
                .collect();
            format!("{point}: {}", barriers.join(", "))
        })
        .collect()
}

/// Trace lines with each call's transitions in one order: transitions in one barrier call are
/// independent, so a call is compared as a multiset within its point.
pub(super) fn canonical(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| match l.split_once(": ") {
            Some((point, batch)) => {
                let mut barriers: Vec<_> = batch.split(", ").collect();
                barriers.sort_unstable();
                format!("{point}: {}", barriers.join(", "))
            }
            None => l.clone(),
        })
        .collect()
}

/// Trace lines without their transition points, as the barrier calls a list makes show them.
pub(super) fn unlabeled(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.split_once(": ").map_or(l.clone(), |(_, b)| b.to_string()))
        .collect()
}

/// The `ResourceBarrier` calls made since the last call, one line a call, each labelled with
/// the last command or transition point the recorder marked before it, as the trace labels
/// its batches, and marked `(after its work)` when native work of that point (a copy, clear,
/// draw, resolve or target binding) came before it, which no derived batch is; each
/// transition's resource is named by the handle or surface the device holds it under.
pub(super) fn calls(device: &D3d12Device) -> Vec<String> {
    let mut names = BTreeMap::new();
    for ((kind, index), object) in &device.objects {
        match object {
            Object::Buffer(b) if *kind == Kind::Buffer as u32 => {
                names.insert(b.raw.as_raw() as usize, format!("b{index}"));
            }
            Object::Texture(t) => {
                names.insert(t.resource.raw.as_raw() as usize, format!("t{index}"));
            }
            _ => {}
        }
    }
    for (id, surface) in &device.surfaces {
        for b in &surface.chain.buffers {
            names.insert(b.as_raw() as usize, format!("s{id}"));
        }
    }
    let recorded = crate::ffi::RECORDED.with(|r| std::mem::take(&mut *r.borrow_mut()));
    let (mut label, mut worked) = (String::new(), false);
    let mut out = vec![];
    for entry in recorded {
        match entry {
            crate::ffi::Recorded::Mark(mark) => (label, worked) = (mark, false),
            crate::ffi::Recorded::Work => worked = true,
            crate::ffi::Recorded::Barriers(call) => {
                let barriers: Vec<_> = call
                    .iter()
                    .map(|&(raw, sub, before, after)| {
                        let name = names.get(&raw).cloned().unwrap_or(format!("?{raw:x}"));
                        barrier(&name, sub, before, after)
                    })
                    .collect();
                let after = if worked { " (after its work)" } else { "" };
                out.push(format!("{label}{after}: {}", barriers.join(", ")));
            }
        }
    }
    out
}

/// Each frame's trace under `rule`, the frames run in order on one device.
pub(super) fn derive(frames: &[Frame], rule: Rule) -> Vec<Vec<String>> {
    let (mut model, mut committed) = (Model::default(), Committed::new());
    frames
        .iter()
        .map(|frame| {
            model.learn(frame);
            let plan = states::plan(frame, &model, &committed, rule);
            let lines = text(&plan.batches);
            plan.commit(&mut committed);
            lines
        })
        .collect()
}

/// The frames a case runs on this executor: an indirect draw it does not grant is replaced
/// by the case's direct equivalent, as the corpus check runs it.
pub(super) fn as_run(case: &super::parity::fixtures::Case) -> Vec<Frame> {
    let mut frames = case.frames.clone();
    if let Some(direct) = &case.direct {
        for frame in &mut frames {
            for c in &mut frame.commands {
                if matches!(
                    c,
                    Command::DrawIndirect(..) | Command::DrawIndexedIndirect(..)
                ) {
                    *c = direct.clone();
                }
            }
        }
    }
    frames
}

const STAGES_WGSL: &str = "@group(0) @binding(0) var t: texture_2d<f32>;
struct Out { @builtin(position) p: vec4f, @location(0) c: vec4f }
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    let p = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return Out(vec4f(p[i], 0, 1), textureLoad(t, vec2i(0, 0), 0));
}
@fragment fn fs(o: Out) -> @location(0) vec4f {
    return o.c * 0.5 + textureLoad(t, vec2i(1, 1), 0) * 0.5;
}";

fn target(usage: TextureUsage, samples: SampleCount) -> TextureDesc {
    TextureDesc {
        size: Size {
            width: 4,
            height: 4,
        },
        format: Format::Rgba8Unorm,
        usage,
        samples,
        layers: 0,
    }
}

fn pass(
    view: u32,
    colour: [f32; 4],
    resolve: Option<u32>,
    store: Store,
    reads: Vec<u32>,
) -> Command {
    Command::BeginRenderPass(PassDesc {
        colors: vec![ColorAttachment {
            view: h(view),
            resolve: resolve.map(h),
            load: ColorLoad::Clear(colour.map(Scalar::new)),
            store,
        }],
        depth: None,
        reads: reads.into_iter().map(h).collect(),
        pass: 0,
    })
}

/// A texture rendered, copied out, sampled by both stages of one draw, then written: the
/// corpus has no frame whose write follows reads at two stages, which this one covers.
pub(super) fn reads_at_two_stages() -> Frame {
    let mut bytes = STAGES_WGSL.as_bytes().to_vec();
    let mut put = |data: &[u8]| {
        let at = bytes.len() as u32;
        bytes.extend_from_slice(data);
        ByteRange {
            offset: at,
            length: data.len() as u32,
        }
    };
    let source = ByteRange {
        offset: 0,
        length: STAGES_WGSL.len() as u32,
    };
    let (vs, fs) = (put(b"vs"), put(b"fs"));
    let red = put(&[255, 0, 0, 255].repeat(16));
    let all = TextureUsage(
        TextureUsage::RENDER_ATTACHMENT.0
            | TextureUsage::TEXTURE_BINDING.0
            | TextureUsage::COPY_SRC.0
            | TextureUsage::COPY_DST.0,
    );
    let whole = Rect {
        x: 0,
        y: 0,
        width: 4,
        height: 4,
    };
    let commands = vec![
        Command::CreateTexture(h(0), target(all, SampleCount::One)),
        Command::CreateTextureView(h(0), h(0)),
        Command::CreateTexture(h(1), target(ATTACHMENT, SampleCount::One)),
        Command::CreateTextureView(h(1), h(1)),
        Command::CreateTexture(
            h(2),
            target(
                TextureUsage::COPY_DST | TextureUsage::COPY_SRC,
                SampleCount::One,
            ),
        ),
        Command::CreateBindGroupLayout(
            h(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::VertexFragment,
                kind: BindingKind::Texture,
            }],
        ),
        Command::CreateBindGroup(
            h(0),
            h(0),
            vec![Binding {
                binding: 0,
                resource: BindingResource::Texture(h(0)),
            }],
        ),
        Command::CreatePipelineLayout(h(0), vec![h(0)]),
        Command::CreateShaderModule(h(0), source, Capabilities::default()),
        Command::CreateRenderPipeline(
            h(0),
            PipelineDesc {
                layout: h(0),
                shader: h(0),
                vertex_entry: vs,
                fragment_entry: Some(fs),
                vertices: vec![],
                targets: vec![ColorTarget {
                    format: Format::Rgba8Unorm,
                    blend: None,
                    write_mask: 15,
                }],
                depth: None,
                topology: Topology::TriangleList,
                strip_index: None,
                samples: SampleCount::One,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ),
        pass(0, [0., 1., 0., 1.], None, Store::Store, vec![]),
        Command::EndRenderPass,
        Command::CopyTexture {
            source: h(0),
            region: whole.clone(),
            target: h(2),
            x: 0,
            y: 0,
        },
        pass(1, [0., 0., 0., 1.], None, Store::Store, vec![0]),
        Command::SetPipeline(h(0)),
        Command::SetBindGroup(0, h(0)),
        Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
        Command::EndRenderPass,
        Command::WriteTexture(h(0), whole, red, 16, 0),
        Command::ReadTexture {
            texture: h(0),
            into: 0,
        },
        Command::ReadTexture {
            texture: h(1),
            into: 1,
        },
        Command::ReadTexture {
            texture: h(2),
            into: 2,
        },
    ];
    Frame { commands, bytes }
}

/// A four-sample target cleared, resolved and discarded, twice: the corpus has no discard.
fn resolve_and_discard() -> Vec<Frame> {
    let again = |into| {
        vec![
            pass(0, [0., 0., 1., 1.], Some(1), Store::Discard, vec![]),
            Command::EndRenderPass,
            Command::ReadTexture {
                texture: h(1),
                into,
            },
        ]
    };
    let mut first = vec![
        Command::CreateTexture(
            h(0),
            target(TextureUsage::RENDER_ATTACHMENT, SampleCount::Four),
        ),
        Command::CreateTextureView(h(0), h(0)),
        Command::CreateTexture(h(1), target(ATTACHMENT, SampleCount::One)),
        Command::CreateTextureView(h(1), h(1)),
    ];
    first.extend(again(0));
    [first, again(1)]
        .into_iter()
        .map(|commands| Frame {
            commands,
            bytes: vec![],
        })
        .collect()
}

/// The frames this file adds, as cases the corpus check can replay.
pub(super) fn hand_cases() -> Vec<super::parity::fixtures::Case> {
    let case = |name, frames: Vec<Frame>, bytes| super::parity::fixtures::Case {
        name,
        frames,
        capabilities: Capabilities::default(),
        bytes,
        direct: None,
    };
    vec![
        case("reads at two stages", vec![reads_at_two_stages()], 3 * 64),
        case("resolve and discard", resolve_and_discard(), 2 * 64),
    ]
}

/// The frames with hand-written traces, and what each covers:
/// - instanced quads: buffers promoted by their uploads, then moved to the vertex and
///   constant state in one batch with the colour and depth attachments; a readback, then a
///   shared texture left common;
/// - texture copies: copies both ways between two textures, so a copy destination after a
///   copy source (a write after a read), and runs that end where a command needs a barrier on
///   what the run already used;
/// - four-sample resolve: the resolve point;
/// - mip sampling: three uploads to three subresources of a six-subresource texture in one
///   run, then sampling every subresource, whose states differ, so each takes its own barrier;
/// - indexed strip: an uploaded buffer moved to the index state;
/// - depth only: a depth attachment written by two passes with no barrier between them;
/// - packed uploads: a storage buffer promoted in each frame it is used, since buffers decay,
///   and a texture whose state the next frame starts from;
/// - reads at two stages: a write after a copy read and reads by both shader stages, which
///   waits on all three;
/// - resolve and discard: the discard point after a resolve, in two frames.
fn hand() -> Vec<(&'static str, usize, Vec<&'static str>)> {
    vec![
        (
            "instanced quads",
            0,
            vec![
                "before 15: b0 CD>VCB, b1 CD>VCB, b2 CD>VCB, t0 COMMON>RT, t1 COMMON>DW",
                "before 22: t0 RT>CS",
                "before 23: t0 CS>COMMON",
            ],
        ),
        (
            "texture copies",
            0,
            vec![
                "before 3: t0 COMMON>CD",
                "before 4: t1 COMMON>RT",
                "before 6: t0 CD>CS, t1 RT>CD",
                "before 7: t0 CS>CD, t1 CD>CS",
                "before 8: t0 CD>CS",
            ],
        ),
        (
            "four-sample resolve",
            0,
            vec![
                "before 7: t0 COMMON>RT",
                "resolve 10: t0 RT>RS, t1 COMMON>RD",
                "before 11: t1 RD>CS",
            ],
        ),
        (
            "mip sampling",
            0,
            vec![
                "before 10: t0/0 COMMON>CD, t0/3 COMMON>CD, t0/4 COMMON>CD",
                "before 13: t0/0 CD>PSR, t0/1 COMMON>PSR, t0/2 COMMON>PSR, t0/3 CD>PSR, \
                 t0/4 CD>PSR, t0/5 COMMON>PSR, t1 COMMON>RT",
                "before 18: t1 RT>CS",
            ],
        ),
        (
            "indexed strip",
            0,
            vec!["before 7: b0 CD>IB, t0 COMMON>RT", "before 12: t0 RT>CS"],
        ),
        (
            "depth only",
            0,
            vec![
                "before 8: t2 COMMON>DW",
                "before 12: t0 COMMON>RT",
                "before 16: t0 RT>CS",
            ],
        ),
        ("packed uploads", 0, vec![]),
        ("packed uploads", 1, vec![]),
        ("packed uploads", 2, vec![]),
        (
            "packed uploads",
            3,
            vec!["before 0: t0 COMMON>RT", "before 5: t0 RT>CS"],
        ),
        ("packed uploads", 4, vec![]),
        (
            "packed uploads",
            5,
            vec!["before 0: t0 CS>RT", "before 5: t0 RT>CS"],
        ),
        (
            "reads at two stages",
            0,
            vec![
                "before 10: t0 COMMON>RT",
                "before 12: t0 RT>CS, t2 COMMON>CD",
                "before 13: t0 CS>NPSR|PSR|CS, t1 COMMON>RT",
                "before 18: t0 NPSR|PSR|CS>CD",
                "before 19: t0 CD>CS, t1 RT>CS, t2 CD>CS",
            ],
        ),
        (
            "resolve and discard",
            0,
            vec![
                "before 4: t0 COMMON>RT",
                "resolve 5: t0 RT>RS, t1 COMMON>RD",
                "discard 5: t0 RS>RT",
                "before 6: t1 RD>CS",
            ],
        ),
        (
            "resolve and discard",
            1,
            vec![
                "resolve 1: t0 RT>RS, t1 CS>RD",
                "discard 1: t0 RS>RT",
                "before 2: t1 RD>CS",
            ],
        ),
    ]
}

fn all_cases() -> Vec<super::parity::fixtures::Case> {
    let mut cases = super::parity::fixtures::cases();
    cases.extend(hand_cases());
    cases
}

/// The hand-written frames whose derived trace under `rule` differs from the hand trace.
fn differing(rule: Rule) -> Vec<String> {
    let cases = all_cases();
    let mut out = vec![];
    for (name, frame, expected) in hand() {
        let case = cases.iter().find(|c| c.name == name).expect("named case");
        let derived = &derive(&as_run(case), rule)[frame];
        if *derived != expected {
            out.push(format!("{name} #{frame}: {derived:#?}"));
        }
    }
    out
}

#[test]
fn hand_traces_match_the_tracker() {
    let differ = differing(Rule::Kept);
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

/// Every corpus frame without a hand trace keeps the trace pinned in `barriers.txt`.
#[test]
fn every_other_corpus_frame_keeps_its_pinned_trace() {
    let hand = hand();
    let mut out = String::new();
    for case in super::parity::fixtures::cases() {
        for (frame, lines) in derive(&as_run(&case), Rule::Kept).into_iter().enumerate() {
            if hand.iter().any(|(n, f, _)| *n == case.name && *f == frame) {
                continue;
            }
            out.push_str(&format!("== {} #{frame}\n", case.name));
            for line in lines {
                out.push_str(&line);
                out.push('\n');
            }
        }
    }
    let pinned = include_str!("barriers.txt");
    if out != pinned {
        eprintln!("--- derived traces\n{out}--- end");
    }
    assert!(out == pinned, "a derived trace differs from barriers.txt");
}

/// Seeded: the tracker drops every barrier into the copy-source state; frames with a
/// readback or a copy differ from their hand traces.
#[test]
fn seeded_dropped_barrier_is_refused() {
    let differ = differing(Rule::DropCopySource);
    assert!(
        differ.iter().any(|d| d.starts_with("texture copies")),
        "{differ:?}"
    );
}

/// Seeded: a texture moves as a whole from its first subresource's state; mip sampling,
/// whose subresources are in different states, differs.
#[test]
fn seeded_whole_resource_state_is_refused() {
    let differ = differing(Rule::WholeResource);
    assert!(
        differ.iter().any(|d| d.starts_with("mip sampling")),
        "{differ:?}"
    );
}

/// Seeded: a write after reads takes no barrier; the copy destination after a copy source
/// and the write after reads at two stages differ.
#[test]
fn seeded_write_without_waiting_on_reads_is_refused() {
    let differ = differing(Rule::UnorderedWrite);
    for name in ["texture copies", "reads at two stages"] {
        assert!(
            differ.iter().any(|d| d.starts_with(name)),
            "{name}: {differ:?}"
        );
    }
}

/// Seeded: the reads since the last write are replaced by the newest, so the write after
/// reads at two stages would wait only on the shader reads. Legacy barriers serialize, so
/// neither the debug layer nor a readback can see this; the hand trace refuses it.
#[test]
fn seeded_forgotten_read_is_refused() {
    let differ = differing(Rule::ReplaceReads);
    assert!(
        differ.iter().any(|d| d.starts_with("reads at two stages")),
        "{differ:?}"
    );
}

/// The added frames run on the reference and on this executor byte for byte, under the
/// debug layer, with the barriers the hand traces name.
#[test]
fn hand_frames_match_the_reference() {
    let _serial = serial();
    for case in hand_cases() {
        let compared = super::parity::parity(&case, false);
        assert_eq!(compared, case.bytes, "{}", case.name);
    }
}

/// The seeded tracker defects the debug layer can see are reported by it on the device:
/// a dropped barrier, a whole-resource state and a write that does not wait on a read.
#[test]
fn seeded_tracker_defects_are_reported_by_the_debug_layer() {
    let _serial = serial();
    let cases = all_cases();
    for (rule, name) in [
        (Rule::DropCopySource, "texture copies"),
        (Rule::WholeResource, "mip sampling"),
        (Rule::UnorderedWrite, "reads at two stages"),
    ] {
        let case = cases.iter().find(|c| c.name == name).unwrap();
        let (frames, records) = baked_frames(&case.frames);
        let mut device = observed(Capabilities::default());
        device
            .register_shaders(records.into_iter().map(|(_, r)| r).collect())
            .unwrap();
        device.seed = Seed::Tracker(rule);
        for (i, frame) in frames.iter().enumerate() {
            device.submit(SubmissionId(i as u64 + 1), frame);
        }
        device.wait_idle().unwrap();
        let messages = device.take_debug_messages();
        assert!(!messages.is_empty(), "{rule:?} on {name}: no report");
        eprintln!("{rule:?} on {name}: {}", messages[0]);
    }
}

/// Replays a corpus case's first frame on a device with `seed`, returning the barrier calls
/// it made and the frame's derived trace.
fn replayed(name: &str, seed: Seed, split: bool) -> (Vec<String>, Vec<String>) {
    let case = super::parity::fixtures::cases()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap();
    let derived = derive(&as_run(&case), Rule::Kept).remove(0);
    let (frames, records) = baked_frames(&case.frames);
    let mut device = native(Capabilities::default());
    device
        .register_shaders(records.iter().map(|(_, r)| r.clone()).collect())
        .unwrap();
    device.seed = seed;
    calls(&device);
    crate::ffi::SPLIT_BARRIERS.with(|s| s.set(split));
    replay(&mut device, SubmissionId(1), &frames[0]);
    crate::ffi::SPLIT_BARRIERS.with(|s| s.set(false));
    let made = calls(&device);
    assert_clean(device, name);
    (made, derived)
}

/// Seeded: the five transitions before instanced quads' pass sent to the runtime as five
/// calls, at the native call itself, draw the same pixels; the calls recorded there refuse
/// them. Unseeded, the calls are the hand trace's batches at its points.
#[test]
fn seeded_split_batches_are_refused_at_the_ffi_boundary() {
    let _serial = serial();
    let (made, derived) = replayed("instanced quads", Seed::None, false);
    assert_eq!(made, derived);
    let (made, derived) = replayed("instanced quads", Seed::None, true);
    eprintln!("split at the native call: {made:?}");
    assert_ne!(made, derived, "split batches passed");
}

/// Seeded: depth only's colour attachment's transition recorded before the depth pass's
/// draw, which does not use it, draws the same pixels and keeps the batches' order, so a
/// comparison of the batches alone passes it; their marked points refuse it.
#[test]
fn seeded_early_batch_is_refused_by_its_point() {
    let _serial = serial();
    let (made, derived) = replayed("depth only", Seed::EarlyBatches, false);
    eprintln!("early batch: {made:?} against {derived:?}");
    assert_eq!(
        unlabeled(&made),
        unlabeled(&derived),
        "the batches alone differ"
    );
    assert_ne!(made, derived, "a batch moved past a draw passed");
}

/// A sampleable texture, its view, a 4 x 4 target and its view, and a group sampling the
/// first view.
fn sampled_and_target() -> Frame {
    let usage = TextureUsage(
        TextureUsage::RENDER_ATTACHMENT.0
            | TextureUsage::TEXTURE_BINDING.0
            | TextureUsage::COPY_SRC.0,
    );
    Frame {
        commands: vec![
            Command::CreateTexture(h(0), target(usage, SampleCount::One)),
            Command::CreateTextureView(h(0), h(0)),
            Command::CreateTexture(h(1), target(ATTACHMENT, SampleCount::One)),
            Command::CreateTextureView(h(1), h(1)),
            Command::CreateBindGroupLayout(
                h(0),
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::Fragment,
                    kind: BindingKind::Texture,
                }],
            ),
            Command::CreateBindGroup(
                h(0),
                h(0),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Texture(h(0)),
                }],
            ),
        ],
        bytes: vec![],
    }
}

fn read(texture: u32, into: u64) -> Command {
    Command::ReadTexture {
        texture: h(texture),
        into,
    }
}

/// A group whose texture was destroyed, set in a pass with no draw: shared validation
/// accepts it, and nothing reads the group, so the frame takes only the target's barriers.
#[test]
fn a_group_over_a_destroyed_texture_set_without_a_draw() {
    let _serial = serial();
    let mut device = observed(Capabilities::default());
    replay(&mut device, SubmissionId(1), &sampled_and_target());
    replay(
        &mut device,
        SubmissionId(2),
        &Frame {
            commands: vec![Command::Destroy(Kind::Texture, h(0))],
            bytes: vec![],
        },
    );
    calls(&device);
    let frame = Frame {
        commands: vec![
            pass(1, [0., 1., 0., 1.], None, Store::Store, vec![]),
            Command::SetBindGroup(0, h(0)),
            Command::EndRenderPass,
            read(1, 1),
        ],
        bytes: vec![],
    };
    let replies = replay(&mut device, SubmissionId(3), &frame);
    assert_eq!(readback(&replies), [0, 255, 0, 255].repeat(16));
    assert_eq!(
        calls(&device),
        ["before 0: t1 COMMON>RT", "before 3: t1 RT>CS"]
    );
    assert_clean(device, "destroyed texture");
}

/// A group sampling a pass's own attachment, set with no draw: the attachment stays a render
/// target for the pass's clear.
#[test]
fn a_group_set_without_a_draw_leaves_the_attachment_a_render_target() {
    let _serial = serial();
    let mut device = observed(Capabilities::default());
    replay(&mut device, SubmissionId(1), &sampled_and_target());
    calls(&device);
    let frame = Frame {
        commands: vec![
            pass(0, [1., 0., 0., 1.], None, Store::Store, vec![]),
            Command::SetBindGroup(0, h(0)),
            Command::EndRenderPass,
            read(0, 1),
        ],
        bytes: vec![],
    };
    let replies = replay(&mut device, SubmissionId(2), &frame);
    assert_eq!(readback(&replies), [255, 0, 0, 255].repeat(16));
    assert_eq!(
        calls(&device),
        ["before 0: t0 COMMON>RT", "before 3: t0 RT>CS"]
    );
    assert_clean(device, "unused group");
}

/// Seeded: four-sample resolve's batch at its resolve point issued after the native resolve
/// keeps its point's label, and the recorded work refuses it (the layer reports the resolve
/// too). Seeded: the transitions of each call in reverse order compare equal, since a call
/// is a multiset within its point.
#[test]
fn seeded_batch_after_its_resolve_is_refused_and_reordered_calls_are_not() {
    let _serial = serial();
    let case = super::parity::fixtures::cases()
        .into_iter()
        .find(|c| c.name == "four-sample resolve")
        .unwrap();
    let derived = derive(&as_run(&case), Rule::Kept).remove(0);
    let (frames, records) = baked_frames(&case.frames);
    let mut device = observed(Capabilities::default());
    device
        .register_shaders(records.iter().map(|(_, r)| r.clone()).collect())
        .unwrap();
    device.seed = Seed::LateResolveBarriers;
    calls(&device);
    replay(&mut device, SubmissionId(1), &frames[0]);
    let late = calls(&device);
    let reports = device.take_debug_messages();
    eprintln!(
        "late resolve batch: {late:?}; {} layer reports",
        reports.len()
    );
    let without_work: Vec<_> = late
        .iter()
        .map(|l| l.replace(" (after its work)", ""))
        .collect();
    assert_eq!(without_work, derived, "the points alone differ");
    assert_ne!(
        canonical(&late),
        canonical(&derived),
        "a batch after its resolve passed"
    );
    drop(device);
    let (reordered, derived) = replayed("instanced quads", Seed::ReorderedBatches, false);
    eprintln!("reordered: {reordered:?}");
    assert_ne!(reordered, derived);
    assert_eq!(canonical(&reordered), canonical(&derived));
}
