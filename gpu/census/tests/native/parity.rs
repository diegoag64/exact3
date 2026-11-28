//! Every recorded variant is created on the Vulkan executor without drawing, and each
//! distinct pair of entry points a module's pipelines use draws one triangle there and on
//! the reference. Each module preflights on a device of its own and each draw has one:
//! the pinned layer does not follow host waits on a timeline semaphore, which the
//! executor's public devices complete on (gpu/vulkan/awaited.toml, timeline_host_waits).
use super::draw::{Outcome, make, parity, pipeline_only, priority, submit};
use super::{layouts, validator};
use crate::corpus::{Census, Variant, short};
use exact_gpu_bake::bake_vulkan;
use exact_gpu_device::*;
use exact_gpu_manifest::vulkan::BakedVulkanShader;
use exact_gpu_vulkan::VulkanDevice;
use exact_gpu_wgpu::WgpuDevice;
use std::collections::BTreeMap;

fn device(shader: &BakedVulkanShader) -> Result<VulkanDevice, String> {
    let mut vk = VulkanDevice::with_validation(Default::default())?;
    // SAFETY: each entry came directly from bake_vulkan with the pinned validator.
    unsafe { vk.register_shaders(vec![shader.clone()])? };
    Ok(vk)
}

#[cfg(debug_assertions)]
fn untouched(vk: &VulkanDevice, what: &str) {
    let c = vk.counters();
    let counts = (
        c.command_buffers,
        c.resources,
        c.pipelines,
        c.queue_submissions,
    );
    assert_eq!(counts, (0, 0, 0, 0), "{what} reached the driver");
}

/// The diagnostics a device leaves: unused-output warnings are counted, anything else fails.
struct Diagnostics {
    warnings: BTreeMap<String, usize>,
    failures: Vec<String>,
}
impl Diagnostics {
    fn read(&mut self, key: &str, vk: VulkanDevice) {
        for message in vk.take_validation_messages() {
            if message.contains("[ WARNING-Shader-OutputNotConsumed ]") {
                let category = message.split(']').next().unwrap_or(&message).to_string();
                *self.warnings.entry(category).or_insert(0) += 1;
            } else {
                self.failures.push(format!("{key}: {message}"));
            }
        }
    }
}

/// The two seeds a missing record must be refused by, before any driver call: an unknown
/// key at the frame's first command, and a vertex layout the artifact does not admit at
/// the pipeline that names it. Then the draw omitted leaves the clear, which parity refuses.
fn seeds(
    v: &Variant,
    shader: &BakedVulkanShader,
    native: &[u8],
    sequence: &mut u32,
) -> Result<(), String> {
    let reflection = &shader.reflection;
    let mut vk = device(shader)?;
    *sequence += 1;
    let mut missing = make(v, reflection, *sequence * 256).frame;
    let Command::CreateBakedShaderModule(_, key, _) = &mut missing.commands[0] else {
        unreachable!()
    };
    *key = ShaderKey([0; 32]);
    #[cfg(debug_assertions)]
    vk.reset_counters();
    let Outcome::Refused(reason) = submit(&mut vk, &missing, (*sequence).into())? else {
        return Err("unregistered shader key reached the draw".into());
    };
    assert!(
        reason.starts_with("command 0: unknown Vulkan shader key"),
        "{reason}"
    );
    #[cfg(debug_assertions)]
    untouched(&vk, "an unknown key");
    println!("missing key: {reason}");

    *sequence += 1;
    let mut unadmitted = make(v, reflection, *sequence * 256).frame;
    let at = unadmitted
        .commands
        .iter()
        .position(|c| matches!(c, Command::CreateRenderPipeline(..)))
        .unwrap();
    let Command::CreateRenderPipeline(_, desc) = &mut unadmitted.commands[at] else {
        unreachable!()
    };
    desc.vertices.push(VertexLayout {
        stride: 12,
        step: VertexStep::Instance,
        attributes: vec![],
    });
    #[cfg(debug_assertions)]
    vk.reset_counters();
    let Outcome::Refused(reason) = submit(&mut vk, &unadmitted, (*sequence).into())? else {
        return Err("an unadmitted vertex layout reached the draw".into());
    };
    let expected = format!("command {at}: missing Vulkan vertex layout");
    assert!(reason.starts_with(&expected), "{reason}");
    #[cfg(debug_assertions)]
    untouched(&vk, "an unadmitted vertex layout");
    println!("unadmitted vertex layout: {reason}");

    *sequence += 1;
    let mut omitted = make(v, reflection, *sequence * 256);
    omitted
        .frame
        .commands
        .retain(|c| !matches!(c, Command::Draw(..)));
    let Outcome::Pixels(blank) = submit(&mut vk, &omitted.frame, (*sequence).into())? else {
        return Err("draw seed was refused before readback".into());
    };
    let refusal = parity(native, &blank, omitted.colour).unwrap_err();
    assert!(refusal.starts_with("byte "), "{refusal}");
    println!("omitted draw: {refusal}");
    let messages = vk.take_validation_messages();
    assert!(
        messages.iter().all(|m| !m.starts_with("ERROR")),
        "{messages:?}"
    );
    Ok(())
}

pub fn run(c: &Census) -> Result<(), String> {
    let validator = validator();
    let vk = VulkanDevice::with_validation(Default::default())?;
    let mut reference = pollster::block_on(WgpuDevice::new_native_comparison(Default::default()))?;
    let adapter = reference.adapter();
    assert_eq!(format!("{:?}", adapter.backend), "Vulkan");
    assert_eq!(
        (adapter.vendor, adapter.device),
        (vk.adapter_identity().vendor, vk.adapter_identity().device)
    );
    println!(
        "adapter {} driver {} {}",
        adapter.name, adapter.driver, adapter.driver_info
    );
    drop(vk);
    let mut drawn = String::new();
    let mut refusals = String::new();
    let mut classes = BTreeMap::<&str, usize>::new();
    let mut accepted = 0usize;
    let mut refused_by = BTreeMap::<String, usize>::new();
    let mut diagnostics = Diagnostics {
        warnings: BTreeMap::new(),
        failures: vec![],
    };
    let mut sequence = 0u32;
    let mut seeded = false;
    for (digest, m) in &c.0 {
        let key = short(digest);
        let layouts = layouts(m);
        let shader = match bake_vulkan(
            &m.text,
            &layouts.values().copied().collect::<Vec<_>>(),
            &validator,
        ) {
            Ok(baked) => baked,
            Err(reason) => {
                let reason = super::failure(&reason);
                drawn.push_str(&format!("{key}\tbake-refused {reason}\n"));
                *classes.entry("bake-refused").or_default() += 1;
                continue;
            }
        };
        let bytes = exact_gpu_manifest::encode_vulkan_manifest(std::slice::from_ref(&shader))?;
        let shader = exact_gpu_manifest::decode_vulkan_manifest(&bytes)?
            .pop()
            .expect("one encoded shader");
        let reflection = &shader.reflection;

        let mut vk = device(&shader)?;
        let mut admitted = BTreeMap::new();
        for (id, v) in &m.variants {
            sequence += 1;
            let frame = pipeline_only(v, reflection, sequence * 256);
            match submit(&mut vk, &frame, sequence.into())? {
                Outcome::Committed => {
                    accepted += 1;
                    admitted.insert(id, v);
                }
                Outcome::Refused(reason) => {
                    let class = reason.split_once(": ").map_or(&*reason, |(_, r)| r);
                    let class = class.split(';').next().unwrap().to_string();
                    *refused_by.entry(class).or_default() += 1;
                    refusals.push_str(&format!("{key}\t{}\t{reason}\n", short(id)));
                    if !v.games.is_empty() {
                        let games = crate::corpus::join(&v.games);
                        diagnostics.failures.push(format!(
                            "{key} {}: {games} request a refused variant: {reason}",
                            short(id)
                        ));
                    }
                }
                Outcome::Pixels(_) => unreachable!("a pipeline-only frame reads nothing back"),
            }
        }
        diagnostics.read(&key, vk);

        let mut pairs = BTreeMap::<(&str, &str), (&[u8; 32], &Variant)>::new();
        for (id, v) in admitted {
            let pair = (
                v.entry(v.desc.vertex_entry),
                v.desc.fragment_entry.map_or("-", |r| v.entry(r)),
            );
            let best = pairs.entry(pair).or_insert((id, v));
            if priority(v) > priority(best.1) {
                *best = (id, v);
            }
        }
        let mut row = Vec::new();
        for ((vertex, fragment), (id, v)) in pairs {
            sequence += 1;
            let probe = make(v, reflection, sequence * 256);
            let mut vk = device(&shader)?;
            let native = match submit(&mut vk, &probe.frame, sequence.into())? {
                Outcome::Pixels(bytes) => bytes,
                Outcome::Refused(e) => {
                    diagnostics.failures.push(format!(
                        "{key} {vertex}/{fragment}: preflighted, then refused: {e}"
                    ));
                    continue;
                }
                Outcome::Committed => unreachable!("a draw frame reads back"),
            };
            diagnostics.read(&key, vk);
            let mut source = probe.frame;
            let offset = source.bytes.len() as u32;
            source.bytes.extend(m.text.as_bytes());
            let Command::CreateBakedShaderModule(h, _, caps) = source.commands[0] else {
                unreachable!()
            };
            let length = m.text.len() as u32;
            source.commands[0] = Command::CreateShaderModule(h, ByteRange { offset, length }, caps);
            let compared = match submit(&mut reference, &source, sequence.into()) {
                Ok(Outcome::Pixels(bytes)) => parity(&bytes, &native, probe.colour),
                Ok(Outcome::Refused(e)) => Err(format!("reference refused {e}")),
                Ok(Outcome::Committed) => Err("reference read nothing back".into()),
                Err(e) => Err(e),
            };
            // Each drawn pair: its descriptor, which names its entries, and its readback's digest.
            let digest = short(&exact_gpu_manifest::sha256(&native));
            let (class, detail) = match compared {
                Ok(true) => ("equal", digest),
                // Both left the clear colour: the fixed data draws nothing for these entries.
                Ok(false) => ("equal, clear", format!("clear:{digest}")),
                Err(e) => {
                    diagnostics
                        .failures
                        .push(format!("{key} {vertex}/{fragment} {e}"));
                    ("differing", e)
                }
            };
            *classes.entry(class).or_default() += 1;
            row.push(format!("{}={detail}", short(id)));
            if !seeded && m.renderers.contains("pixel-clear") {
                seeds(v, &shader, &native, &mut sequence)?;
                seeded = true;
            }
        }
        drawn.push_str(&format!("{key}\t{}\n", row.join(" ")));
    }
    let refused: usize = refused_by.values().sum();
    println!(
        "preflight accepted {accepted}, refused {refused} {refused_by:?}; drawn {classes:?}; \
         validation warnings {:?}",
        diagnostics.warnings
    );
    let mut failures = diagnostics.failures;
    if !seeded {
        failures.push("the missing-record and omitted-draw seeds were never exercised".into());
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    let preflight = format!("accepted\t{accepted}\nrefused\t{refused}\n{refusals}");
    crate::checked_file("preflight.tsv", &preflight)?;
    crate::checked_file("parity.tsv", &drawn)
}
