//! Shader compiler probes. Each probe makes one corpus pipeline, with only the shader module
//! and layouts it needs, on one executor, so a driver whose compiler fails can be searched one
//! process per probe: `EXACT_VULKAN_PROBE=<name>` selects a probe and `probe_names` prints
//! every name. `EXACT_VULKAN_PROBE_WORDS=<file>[,<file>...]` gives the Vulkan executor's probe
//! those SPIR-V files in place of the baked modules, unchecked, to try a variant of a shader:
//! one file serves every entry, or there is one for each reflected entry, in order;
//! `EXACT_VULKAN_PROBE_ENTRIES=<vertex>,<fragment>` renames its entries to match a variant (an
//! empty fragment name leaves the fragment stage out). Unset, each probe test makes every probe
//! in turn on a device of its own. Each prints the time its pipeline-creating submission took,
//! and the Vulkan executor's also the time inside its native pipeline calls, summed over the
//! threads that made them.
//! `EXACT_VULKAN_PROBE_NO_CACHE` makes the Vulkan executor's pipelines with no pipeline cache.
//!
//! `EXACT_VULKAN_PROBE_MATCH=<knob>[,<knob>...]` makes what the Vulkan executor's probes hand
//! the driver match what the reference hands it, one respect a knob (`KNOBS`), or in every one
//! with `all`; `EXACT_VULKAN_PROBE_LOG` prints each structure handed. Both are read here and
//! nowhere else, and reach the device through `model::match_reference` on this thread.
use super::{generated_frames::sequence, *};
use std::collections::BTreeSet;

struct Probe {
    name: String,
    origin: String,
    shader: usize,
    capabilities: Capabilities,
    frame: Frame,
}

/// Every distinct pipeline of the fixtures and the generated sequences the corpus replays.
fn probes() -> Vec<Probe> {
    let shaders = baked();
    let mut sources: Vec<_> = fixtures::cases()
        .into_iter()
        .map(|c| (c.name.to_owned(), c.capabilities, c.frames))
        .collect();
    sources.extend((0..24).map(|seed| {
        let name = format!("generated seed {seed}");
        (name, Capabilities::default(), sequence(seed))
    }));
    sources.push(("painter".into(), Capabilities::default(), vec![painter()]));
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (origin, capabilities, frames) in sources {
        let (mut modules, mut groups, mut layouts) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        for (n, frame) in frames.iter().enumerate() {
            let frame = rewrite(frame, &shaders);
            for command in &frame.commands {
                match command {
                    Command::CreateBakedShaderModule(h, key, requires) => {
                        modules.insert(h.index, (*key, *requires));
                    }
                    Command::CreateBindGroupLayout(h, entries) => {
                        groups.insert(h.index, entries.clone());
                    }
                    Command::CreatePipelineLayout(h, sets) => {
                        layouts.insert(h.index, sets.iter().map(|g| g.index).collect::<Vec<_>>());
                    }
                    Command::CreateRenderPipeline(_, desc) => {
                        let (key, requires) = modules[&desc.shader.index];
                        let mut bytes = vec![];
                        let mut put = |range| {
                            let text = arena(&frame, range).unwrap();
                            let at = ByteRange {
                                offset: bytes.len() as u32,
                                length: text.len() as u32,
                            };
                            bytes.extend_from_slice(text);
                            at
                        };
                        let mut desc = desc.clone();
                        desc.vertex_entry = put(desc.vertex_entry);
                        desc.fragment_entry = desc.fragment_entry.map(&mut put);
                        let sets: Vec<_> = layouts[&desc.layout.index]
                            .iter()
                            .map(|g| groups[g].clone())
                            .collect();
                        (desc.layout, desc.shader) = (Handle::new(0, 1), Handle::new(0, 1));
                        let mut commands = vec![Command::CreateBakedShaderModule(
                            Handle::new(0, 1),
                            key,
                            requires,
                        )];
                        let set = |i| Handle::new(i as u32, 1);
                        commands.extend(
                            sets.into_iter().enumerate().map(|(i, entries)| {
                                Command::CreateBindGroupLayout(set(i), entries)
                            }),
                        );
                        let count = commands.len() - 1;
                        commands.push(Command::CreatePipelineLayout(
                            Handle::new(0, 1),
                            (0..count).map(set).collect(),
                        ));
                        commands.push(Command::CreateRenderPipeline(Handle::new(0, 1), desc));
                        let frame = Frame { commands, bytes };
                        if seen.insert(format!("{frame:?}")) {
                            out.push(Probe {
                                name: format!("p{}", out.len()),
                                origin: format!("{origin}, frame {}", n + 1),
                                shader: shaders
                                    .iter()
                                    .position(|(_, s)| s.reflection.key == key)
                                    .unwrap(),
                                capabilities: capabilities | requires,
                                frame,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// The painter's pipeline, as its resources make it.
fn painter() -> Frame {
    let mut bytes = vec![];
    let mut put = |text: &[u8]| {
        let at = ByteRange {
            offset: bytes.len() as u32,
            length: text.len() as u32,
        };
        bytes.extend_from_slice(text);
        at
    };
    let source = put(PAINTER_WGSL.as_bytes());
    let (vertex_entry, fragment) = (put(b"vs_main"), put(b"fs_main"));
    let blend = BlendComponent {
        src: BlendFactor::One,
        dst: BlendFactor::OneMinusSrcAlpha,
        operation: BlendOp::Add,
    };
    let binding = |binding, visibility, kind| BindingLayout {
        binding,
        visibility,
        kind,
    };
    let commands = vec![
        Command::CreateShaderModule(Handle::new(0, 1), source, Capabilities::default()),
        Command::CreateBindGroupLayout(
            Handle::new(0, 1),
            vec![
                binding(0, Stages::Vertex, BindingKind::Uniform),
                binding(1, Stages::Fragment, BindingKind::Texture),
            ],
        ),
        Command::CreatePipelineLayout(Handle::new(0, 1), vec![Handle::new(0, 1)]),
        Command::CreateRenderPipeline(
            Handle::new(0, 1),
            PipelineDesc {
                layout: Handle::new(0, 1),
                shader: Handle::new(0, 1),
                vertex_entry,
                fragment_entry: Some(fragment),
                vertices: vec![exact_gpu_painter::vertex_layout()],
                targets: vec![ColorTarget {
                    format: Format::Bgra8Unorm,
                    blend: Some(BlendState {
                        color: blend.clone(),
                        alpha: blend,
                    }),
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
    ];
    Frame { commands, bytes }
}

fn selected() -> Vec<Probe> {
    let all = probes();
    let Ok(name) = std::env::var("EXACT_VULKAN_PROBE") else {
        return all;
    };
    let one: Vec<_> = all.into_iter().filter(|p| p.name == name).collect();
    assert_eq!(one.len(), 1, "no probe {name}; probe_names lists them");
    one
}

fn entry(frame: &Frame, range: ByteRange) -> &str {
    std::str::from_utf8(arena(frame, range).unwrap()).unwrap()
}

#[test]
fn probe_names() {
    let shaders = baked();
    for (i, (wgsl, s)) in shaders.iter().enumerate() {
        let entries: Vec<_> = s.reflection.entries.iter().map(|e| &e.name).collect();
        let first = wgsl.trim().lines().next().unwrap_or_default();
        let words: Vec<_> = s.modules.iter().map(Vec::len).collect();
        let seal = s.manifest_sha256.map(|b| format!("{b:02x}")).concat();
        let game_record = include_str!("../../baked-shaders.txt")
            .lines()
            .any(|line| line == seal);
        eprintln!(
            "shader s{i}: seal {seal}, game record {game_record}, words {words:?}, entries {entries:?}, {first}"
        );
    }
    for p in probes() {
        let Some(Command::CreateRenderPipeline(_, desc)) = p.frame.commands.last() else {
            unreachable!()
        };
        let fragment = desc.fragment_entry.map(|r| entry(&p.frame, r));
        let vertex = entry(&p.frame, desc.vertex_entry);
        eprintln!(
            "probe {}: shader s{} {vertex} {fragment:?}, from {}",
            p.name, p.shader, p.origin
        );
    }
}

/// Each respect in which a probe can match the reference, by the name
/// `EXACT_VULKAN_PROBE_MATCH` takes: what the instance calls itself, the device without
/// `VK_KHR_maintenance5`, render passes with the dynamic rendering feature off,
/// first-generation barriers with the second synchronization feature off, the reference's
/// further device features, no creation feedback, the reference's dynamic states and sample
/// mask, and no pipeline cache.
const KNOBS: [&str; 8] = [
    "engine",
    "maintenance5",
    "rendering",
    "barriers",
    "features",
    "feedback",
    "states",
    "cache",
];

/// What the variables ask the Vulkan executor's probes to match, whether they also make
/// pipelines with no cache, and the name the readings are printed under.
fn matched() -> (crate::model::Matched, bool, String) {
    let asked = std::env::var("EXACT_VULKAN_PROBE_MATCH").unwrap_or_default();
    let mut names: Vec<&str> = asked.split(',').filter(|name| !name.is_empty()).collect();
    if names == ["all"] {
        names = KNOBS.to_vec();
    }
    let has = |knob: &str| names.contains(&knob);
    for name in &names {
        assert!(KNOBS.contains(name), "no knob {name}: {KNOBS:?} or all");
    }
    let matched = crate::model::Matched {
        engine: has("engine"),
        maintenance5: has("maintenance5"),
        rendering: has("rendering"),
        barriers: has("barriers"),
        features: has("features"),
        feedback: has("feedback"),
        states: has("states"),
        log: std::env::var_os("EXACT_VULKAN_PROBE_LOG").is_some(),
    };
    let no_cache = has("cache") || std::env::var_os("EXACT_VULKAN_PROBE_NO_CACHE").is_some();
    let label = if asked.is_empty() {
        "shipped".into()
    } else {
        asked
    };
    (matched, no_cache, label)
}

/// Opens a device as the variables ask. The match stays on this thread for the pipelines the
/// device prepares, and `unmatched` ends it.
fn open_matched(capabilities: Capabilities) -> Result<VulkanDevice, String> {
    let (matched, no_cache, _) = matched();
    crate::model::match_reference(matched);
    let validation = std::env::var_os("EXACT_VULKAN_VALIDATION").is_some();
    let d = VulkanDevice::open(capabilities, validation, true)?;
    d.cx.trace.borrow_mut().no_cache = no_cache;
    matched.log(|| format!("pipeline cache argument: none {no_cache}"));
    Ok(d)
}

fn unmatched() {
    crate::model::match_reference(Default::default());
}

fn open(probe: &Probe) -> VulkanDevice {
    open_matched(probe.capabilities)
        .or_else(|e| {
            eprintln!("{}: {e}; opening with the default capabilities", probe.name);
            open_matched(Capabilities::default())
        })
        .unwrap()
}

/// Replays a pipeline-creating frame and prints how long its submission took to commit.
fn timed(d: &mut impl Device, name: &str, frame: &Frame) {
    let start = Instant::now();
    replay(d, SubmissionId(1), frame);
    let ms = start.elapsed().as_secs_f64() * 1000.;
    eprintln!("{name}: pipeline made in {ms:.3} ms");
}

/// The same on the Vulkan executor, under the name of what it matched of the reference, with
/// the time the native pipeline calls took, summed over the threads that made them.
fn timed_matched(d: &mut VulkanDevice, name: &str, frame: &Frame) {
    let label = format!("{name} {}", matched().2);
    timed(d, &label, frame);
    let native = d.cx.pipeline_call_ms();
    eprintln!("{label}: {native:.3} ms in the native pipeline calls, summed over their threads");
}

/// Times the first frame of a baked launch fixture on the Vulkan executor.
/// `EXACT_VULKAN_LAUNCH` names the fixture without an extension, as the reading's `cold0`
/// beside `cold0.exm` and `cold0.vulkan`; unset, there is nothing to time. The device is
/// restricted by `EXACT_VULKAN_PROFILE` as in every test, and `EXACT_VULKAN_PROBE_NO_CACHE`
/// makes its pipelines with no pipeline cache.
#[test]
fn probe_launch_on_this_executor() {
    let Some(fixture) = std::env::var_os("EXACT_VULKAN_LAUNCH") else {
        eprintln!("EXACT_VULKAN_LAUNCH names no launch fixture; nothing timed");
        return;
    };
    let read = |extension: &str| {
        let path = std::path::Path::new(&fixture).with_extension(extension);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    let shaders = exact_gpu_manifest::decode_vulkan_manifest(&read("exm")).unwrap();
    let frame = decode(&read("vulkan")).unwrap();
    let mut d = open_matched(Capabilities::default()).unwrap();
    let no_cache = d.cx.trace.borrow().no_cache;
    let start = Instant::now();
    d.register(shaders).unwrap();
    let registered = start.elapsed().as_secs_f64() * 1000.;
    eprintln!(
        "launch on {:?}, no cache {no_cache}: modules registered in {registered:.3} ms",
        d.profile()
    );
    timed_matched(&mut d, "launch", &frame);
    unmatched();
    eprintln!("launch: {:?}", d.pipeline_cache());
    assert_clean(d, "launch probe");
}

/// Renames a probe's entries, in its frame and its shader's reflection.
fn rename(probe: &mut Probe, shader: &mut BakedVulkanShader) {
    let Frame { commands, bytes } = &mut probe.frame;
    let Some(Command::CreateRenderPipeline(_, desc)) = commands.last_mut() else {
        unreachable!()
    };
    if let Ok(names) = std::env::var("EXACT_VULKAN_PROBE_ENTRIES") {
        let (vertex, fragment) = names.split_once(',').unwrap_or((&names, ""));
        let stages = [
            (Stages::Vertex, Some(&mut desc.vertex_entry), vertex),
            (Stages::Fragment, desc.fragment_entry.as_mut(), fragment),
        ];
        for (stage, range, name) in stages {
            let Some(range) = range.filter(|_| !name.is_empty()) else {
                continue;
            };
            let old = &bytes[range.offset as usize..][..range.length as usize];
            let entry = shader.reflection.entries.iter_mut();
            let entry = entry.filter(|e| e.stage == stage && e.name.as_bytes() == old);
            entry.for_each(|e| e.name = name.into());
            *range = ByteRange {
                offset: bytes.len() as u32,
                length: name.len() as u32,
            };
            bytes.extend_from_slice(name.as_bytes());
        }
        if fragment.is_empty() {
            desc.fragment_entry = None;
        }
    }
}

/// Makes each selected probe's shader module, then its pipeline, on the Vulkan executor.
#[test]
fn probe_pipelines_on_this_executor() {
    let words = std::env::var_os("EXACT_VULKAN_PROBE_WORDS");
    for mut probe in selected() {
        let (_, mut shader) = baked().into_iter().nth(probe.shader).unwrap();
        rename(&mut probe, &mut shader);
        let mut d = open(&probe);
        eprintln!(
            "{}: shader s{} on {:?}",
            probe.name,
            probe.shader,
            d.profile()
        );
        if let Some(list) = &words {
            let list = list.to_str().unwrap();
            let files: Vec<Vec<u32>> = list
                .split(',')
                .map(|path| std::fs::read(path).unwrap())
                .map(|bytes| {
                    bytes
                        .chunks_exact(4)
                        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                        .collect()
                })
                .collect();
            let entries = shader.reflection.entries.len();
            shader.modules = match files.len() {
                1 => vec![files[0].clone(); entries],
                n if n == entries => files,
                n => panic!("{n} SPIR-V files for {entries} entries"),
            };
            let modules = shader
                .modules
                .iter()
                .map(|words| {
                    let info = vk::ShaderModuleCreateInfo::default().code(words);
                    d.cx.shader(&info).map_err(ffi::failure).unwrap()
                })
                .collect();
            let key = shader.reflection.key;
            let artifact = shader;
            d.shaders.insert(key, Rc::new(Shader { artifact, modules }));
            eprintln!("{}: modules made from {list}", probe.name);
        } else {
            d.register(vec![shader]).unwrap();
            eprintln!("{}: modules made", probe.name);
        }
        timed_matched(&mut d, &probe.name, &probe.frame);
        unmatched();
        assert_clean(d, &probe.name);
    }
}

/// Makes each selected probe's pipeline on the reference executor, which translates the
/// shader's source itself.
#[test]
fn probe_pipelines_on_the_reference() {
    for probe in selected() {
        let shaders = baked();
        let (wgsl, shader) = &shaders[probe.shader];
        let mut reference = oracle(Capabilities::default());
        reference
            .register_shaders(vec![source(wgsl, shader)])
            .unwrap();
        eprintln!("{}: shader s{} registered", probe.name, probe.shader);
        timed(
            &mut reference,
            &format!("{} reference", probe.name),
            &probe.frame,
        );
    }
}
