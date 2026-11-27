//! The generated device frames on the full device and on every model: each frame is served,
//! with the reference's bytes on the full device, or refused by name before any Vulkan call,
//! and nothing reaches the driver that the model does not support.
use super::{device_frames::*, generated::collect, *};
use crate::model::{self, MODELS, Model};
use std::collections::BTreeMap;

/// What one selection did with the frames.
#[derive(Default)]
struct Outcome {
    served: usize,
    refused: BTreeMap<String, Vec<String>>,
    /// A refusal after a Vulkan call, a served frame whose bytes differ from the reference's,
    /// or a call the model does not support.
    failures: Vec<String>,
    /// Each frame's refusal, by name.
    refusals: BTreeMap<String, String>,
}

/// Refusals each selection must make, by frame and a word of the reason: each is a
/// check this executor once lacked.
fn expected(selection: Option<Model>) -> Vec<(&'static str, &'static str)> {
    use Model::*;
    let mut rows = vec![
        ("vertex attribute unaligned", "unaligned"),
        (
            "fragment input the vertex entry does not write",
            "stage interface mismatch",
        ),
    ];
    if let Some(m) = selection {
        if m != NarrowFormats {
            rows.push(("vertex slice prefix sentinel", "GPU-selected vertices"));
        }
        if matches!(m, Adreno620 | Minimum11) {
            rows.push(("fragment output at location 5", "stage interface exceeds"));
            rows.push(("texture over 2 GiB", "maxResourceSize"));
        }
        if m == Minimum11 {
            rows.push(("vertex Float32 indexed u32", "fullDrawIndexUint32"));
        }
        if matches!(m, Minimum11 | NarrowFormats) {
            rows.push(("sample Depth32Float Linear", "linear filtering"));
        }
        if m == NarrowFormats {
            rows.push(("pipeline only R8Unorm", "COLOR_ATTACHMENT_BLEND"));
            rows.push(("pipeline only Rgba16Float", "COLOR_ATTACHMENT"));
            rows.push(("vertex Float32x3 direct", "vertex format"));
        }
    }
    rows
}

fn reason(text: &str) -> String {
    let text = text.split("; fix").next().unwrap_or(text);
    text.split(" (")
        .next()
        .unwrap_or(text)
        .chars()
        .take(90)
        .collect()
}

fn run(selection: Option<Model>, frames: &[(Generated, Frame)]) -> Outcome {
    model::select(selection);
    model::take_violations();
    // Each optional capability the frames use is asked for where the device grants it.
    let wanted = Capabilities::INDIRECT_FIRST_INSTANCE | Capabilities::SAMPLE_COUNT_TWO;
    let caps = [
        wanted,
        Capabilities::INDIRECT_FIRST_INSTANCE,
        Capabilities::SAMPLE_COUNT_TWO,
    ]
    .into_iter()
    .find(|&c| VulkanDevice::new(c).is_ok())
    .unwrap_or_default();
    let mut d = native(caps);
    let mut reference = oracle(caps);
    let shaders = baked();
    let device_shaders: Vec<_> = shaders
        .into_iter()
        .filter(|(wgsl, _)| [COLOR, UINT, SAMPLE, SAMPLE_DEPTH].contains(wgsl))
        .collect();
    d.register(device_shaders.iter().map(|(_, s)| s.clone()).collect())
        .unwrap();
    reference
        .register_shaders(device_shaders.iter().map(|(w, s)| source(w, s)).collect())
        .unwrap();
    let mut out = Outcome::default();
    let first = model::first_render_passes();
    for (n, (g, frame)) in frames.iter().enumerate() {
        if g.large && !matches!(selection, Some(Model::Adreno620 | Model::Minimum11)) {
            continue;
        }
        let id = SubmissionId(n as u64 + 1);
        let made = d.cx.trace.borrow().created;
        let actual = collect(&mut d, &[(id, frame.clone())]);
        let violations = model::take_violations();
        for message in d.take_validation_messages() {
            // Vulkan discards an output with no attachment; the layer warns of it.
            if !(g.name == "fragment output at location 5"
                && message.contains("ShaderOutputNotConsumed"))
            {
                out.failures
                    .push(format!("{}: diagnostic: {message}", g.name));
            }
        }
        if !violations.is_empty() {
            out.failures.push(format!(
                "{}: reached the driver unsupported: {violations:?}",
                g.name
            ));
        }
        match actual {
            Ok(actual) => {
                out.served += 1;
                if selection.is_none() {
                    match collect(&mut reference, &[(id, frame.clone())]) {
                        Ok(expected) if expected == actual => {}
                        Ok(_) => out
                            .failures
                            .push(format!("{}: bytes differ from the reference", g.name)),
                        Err(e) => eprintln!(
                            "{}: served; the reference refused it: {}",
                            g.name,
                            reason(&e)
                        ),
                    }
                }
            }
            Err(e) => {
                if d.cx.trace.borrow().created != made {
                    out.failures
                        .push(format!("{}: refused after a Vulkan call: {e}", g.name));
                }
                out.refused
                    .entry(reason(&e))
                    .or_default()
                    .push(g.name.clone());
                out.refusals.insert(g.name.clone(), e);
            }
        }
    }
    let p = d.profile();
    let legacy = p.rendering == Path::Legacy && p.render_pass2 == Path::Legacy;
    let made = model::first_render_passes() - first;
    if legacy != (made > 0) {
        out.failures
            .push(format!("first-generation render passes {made} with {p:?}"));
    }
    eprintln!("{selection:?}: {made} first-generation render passes");
    for (frame, word) in expected(selection) {
        if !out.refusals.get(frame).is_some_and(|r| r.contains(word)) {
            out.failures.push(format!(
                "{frame}: not refused for {word}: {:?}",
                out.refusals.get(frame)
            ));
        }
    }
    for message in d.take_validation_messages() {
        out.failures.push(format!("diagnostic: {message}"));
    }
    model::select(None);
    out
}

/// The full device, then each model, over every generated frame.
#[test]
fn every_generated_frame_is_served_or_refused_before_the_driver_on_every_model() {
    let shaders = baked();
    let frames: Vec<_> = device_frames::frames()
        .into_iter()
        .map(|g| {
            let frame = rewrite(&g.frame, &shaders);
            (g, frame)
        })
        .collect();
    let mut failures = Vec::new();
    for selection in [None].into_iter().chain(MODELS.map(Some)) {
        let out = run(selection, &frames);
        let refused: usize = out.refused.values().map(Vec::len).sum();
        eprintln!(
            "{selection:?}: {} frames, {} served, {refused} refused",
            frames.len(),
            out.served
        );
        for (why, names) in &out.refused {
            eprintln!("  {:3} {why}: {}", names.len(), names.join(", "));
        }
        failures.extend(
            out.failures
                .into_iter()
                .map(|f| format!("{selection:?}: {f}")),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
