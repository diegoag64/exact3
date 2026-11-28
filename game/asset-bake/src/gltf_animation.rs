//! glTF samplers split into simulation content and indexed presentation curves.

use crate::gltf::model_fault;
use crate::gltf_accessor::Accessor;
use crate::gltf_json::Json;
use crate::gltf_motion::no;
use crate::Fault;
use exact_game_asset::animation::clip_id;
use exact_game_asset::animation::{CurveKey, RigNode};
use exact_game_asset::model::NONE;
use exact_game_clips::{Clip, Interp, Key, Kind};

#[path = "gltf_animation_budget.rs"]
mod budget;
pub(crate) use budget::Budget;

type Result<T> = std::result::Result<T, Fault>;
pub(crate) struct BakedAnimation {
    pub name: String,
    pub length: u32,
    pub curves: Vec<Vec<CurveKey>>,
    pub simulation: Clip,
}

pub(crate) fn read(
    json: &Json,
    bin: &[u8],
    nodes: &[RigNode<'_>],
    hz: u32,
    common_root: u32,
    budget: &mut Budget,
) -> Result<Vec<BakedAnimation>> {
    let rows = json
        .get("animations")
        .optional_list()
        .map_err(model_fault)?;
    if !rows.is_empty() && hz == 0 {
        return Err(no(
            "A-model-rate",
            "animations",
            "tick rate must be positive",
        ));
    }
    budget.preflight(json, bin, nodes.len())?;
    let mut out: Vec<BakedAnimation> = Vec::new();
    for (index, a) in rows.iter().enumerate() {
        let context = format!("animations[{index}]");
        let name = a
            .get("name")
            .text()
            .map_err(|w| no("A-model-clip-name", &context, w))?;
        if name.is_empty() || out.iter().any(|a| clip_id(&a.name) == clip_id(name)) {
            return Err(no(
                "A-model-clip-name",
                &context,
                "clip names must be nonempty with distinct name hashes",
            ));
        }
        let samplers = a.get("samplers").list().map_err(model_fault)?;
        let mut curves = vec![Vec::new(); nodes.len() * 3];
        #[cfg(debug_assertions)]
        {
            budget.allocated += curves.capacity() * std::mem::size_of::<Vec<CurveKey>>();
        }
        let mut length = 1u32;
        // Every sampler is checked, including one no channel uses.
        for (s, sampler) in samplers.iter().enumerate() {
            let location = format!("{context}.samplers[{s}]");
            let (_, end) = times(json, bin, sampler, hz, &location)?;
            length = length.max(end);
            let index = sampler
                .get("output")
                .index()
                .map_err(|w| no("A-model-keys", &location, w))?;
            let output = Accessor::read(json, bin, index)
                .map_err(|w| no("A-model-keys", &format!("{location}.accessors[{index}]"), w))?;
            if !output_kind(output) || ![3, 4].contains(&output.components) {
                return Err(no(
                    "A-model-keys",
                    &location,
                    "sampler output must be float VEC3 or float or normalized integer VEC4",
                ));
            }
            for k in 0..output.count {
                output.vector(k).map_err(|w| {
                    no(
                        "A-model-keys",
                        &format!("{location}.accessors[{index}].keys[{k}]"),
                        w,
                    )
                })?;
            }
        }
        for (c, channel) in a
            .get("channels")
            .list()
            .map_err(model_fault)?
            .iter()
            .enumerate()
        {
            let location = format!("{context}.channels[{c}]");
            let target = channel.get("target");
            let source = target
                .get("node")
                .index()
                .map_err(|w| no("A-model-target", &location, w))?;
            let node = nodes
                .iter()
                .position(|n| n.source as usize == source)
                .ok_or_else(|| {
                    no(
                        "A-model-target",
                        &format!("{location}.nodes[{source}]"),
                        "channel is outside the selected model",
                    )
                })?;
            let path = target.get("path").text().map_err(model_fault)?;
            let track = match path {
                "translation" => 0,
                "rotation" => 1,
                "scale" => 2,
                "weights" => {
                    return Err(no(
                        "A-model-morph",
                        &location,
                        "morph animation is unsupported",
                    ))
                }
                _ => {
                    return Err(no(
                        "A-model-target",
                        &location,
                        "channel must target translation, rotation or scale",
                    ))
                }
            };
            if !curves[node * 3 + track].is_empty() {
                return Err(no(
                    "A-model-channel",
                    &location,
                    "duplicate channel for one node and path",
                ));
            }
            let sampler = channel.get("sampler").index().map_err(model_fault)?;
            let s = samplers.get(sampler).ok_or_else(|| {
                no(
                    "A-model-sampler",
                    &format!("{location}.samplers[{sampler}]"),
                    "missing sampler",
                )
            })?;
            let location = format!("{location}.samplers[{sampler}]");
            let (ticks, _) = times(json, bin, s, hz, &location)?;
            let interpolation = if s.get("interpolation").absent() {
                "LINEAR"
            } else {
                s.get("interpolation").text().map_err(model_fault)?
            };
            let interpolation = match interpolation {
                "STEP" => 0,
                "LINEAR" => 1,
                "CUBICSPLINE" => 2,
                _ => return Err(no("A-model-sampler", &location, "unknown interpolation")),
            };
            let output_index = s.get("output").index().map_err(model_fault)?;
            let output = Accessor::read(json, bin, output_index).map_err(|w| {
                no(
                    "A-model-keys",
                    &format!("{location}.accessors[{output_index}]"),
                    w,
                )
            })?;
            let factor = if interpolation == 2 { 3 } else { 1 };
            if !(output.kind == 5126 || (track == 1 && output_kind(output)))
                || output.components != if track == 1 { 4 } else { 3 }
                || output.count != ticks.len() * factor
            {
                return Err(no(
                    "A-model-keys",
                    &location,
                    "output kind or count differs from its sampler",
                ));
            }
            let vector = |i| -> Result<[f32; 4]> {
                let mut v = output
                    .vector(i)
                    .map_err(|w| no("A-model-keys", &format!("{location}.keys[{i}]"), w))?;
                if track != 1 {
                    v[3] = 0.0;
                } else if factor == 1 && output.kind != 5126 {
                    let length = v
                        .iter()
                        .map(|x| f64::from(*x) * f64::from(*x))
                        .sum::<f64>()
                        .sqrt();
                    if length > 0.0 {
                        v = v.map(|x| (f64::from(x) / length) as f32);
                    }
                }
                Ok(v)
            };
            let mut keys = Vec::with_capacity(ticks.len());
            #[cfg(debug_assertions)]
            {
                budget.allocated += keys.capacity() * std::mem::size_of::<CurveKey>();
            }
            for (k, tick) in ticks.iter().copied().enumerate() {
                let value = vector(k * factor + usize::from(factor == 3))?;
                if interpolation == 2 && track == 1 && k + 1 < ticks.len() {
                    let next = vector((k + 1) * 3 + 1)?;
                    if value.iter().zip(next).map(|(a, b)| a * b).sum::<f32>() < 0.0 {
                        return Err(no(
                            "A-model-cubic-sign",
                            &format!("{location}.keys[{k}] to keys[{}]", k + 1),
                            "export with continuous quaternion signs, or add a key between",
                        ));
                    }
                }
                let (out_t, into) = if factor == 3 && k + 1 < ticks.len() {
                    // Preserve glTF's segment after quantization: tangents multiplied
                    // by source seconds / quantized ticks, not simply divided by Hz.
                    let input =
                        Accessor::read(json, bin, s.get("input").index().map_err(model_fault)?)
                            .map_err(model_fault)?;
                    let seconds = f64::from(input.component(k + 1, 0).map_err(model_fault)?)
                        - f64::from(input.component(k, 0).map_err(model_fault)?);
                    let ratio = seconds / f64::from(ticks[k + 1] - tick);
                    (
                        vector(k * 3 + 2)?.map(|v| (f64::from(v) * ratio) as f32),
                        vector((k + 1) * 3)?.map(|v| (f64::from(v) * ratio) as f32),
                    )
                } else {
                    ([0.0; 4], [0.0; 4])
                };
                keys.push(CurveKey {
                    tick,
                    interpolation,
                    value,
                    out: out_t,
                    into,
                });
            }
            let kind = if track == 1 {
                Kind::Rotation
            } else {
                Kind::Vec3
            };
            // The same validator bounds every cubic that the shared evaluator reads.
            Clip::build(name,length).channel(path,kind,keys.iter().copied().map(named).collect()).finish().map_err(|_| no("A-model-keys",&location,"keys fail the clips validator; use finite, unit rotations and representable cubics"))?;
            curves[node * 3 + track] = keys;
        }
        let extras = a.get("extras").get("exact");
        let mut sim = Clip::build(name, length);
        if !extras.get("rootMotion").absent() {
            let source = extras.get("rootMotion").index().map_err(model_fault)?;
            let node = nodes
                .iter()
                .position(|n| n.source as usize == source)
                .ok_or_else(|| {
                    no(
                        "A-model-root",
                        &format!("{context}.rootMotion nodes[{source}]"),
                        "root is outside the selected model",
                    )
                })?;
            let root = nodes[node];
            let keys = &curves[node * 3];
            let rest = [
                root.rest.translation.x,
                root.rest.translation.y,
                root.rest.translation.z,
                0.0,
            ];
            if root.parent != NONE || keys.first().is_none_or(|k| k.tick != 0 || k.value != rest) {
                return Err(no(
                    "A-model-root",
                    &format!("{context}.rootMotion nodes[{source}]"),
                    "root motion needs a scene root translation starting at rest at tick zero",
                ));
            }
            if node as u32 != common_root {
                return Err(no(
                    "A-model-root-scope",
                    &format!("{context}.rootMotion nodes[{source}]"),
                    "place every drawable node and influencing joint under one common root before extracting motion",
                ));
            }
            let motion = keys
                .iter()
                .copied()
                .map(|mut k| {
                    for (i, r) in rest.into_iter().enumerate() {
                        k.value[i] -= r;
                    }
                    named(k)
                })
                .collect();
            sim = sim.channel("root", Kind::Vec3, motion).root("root");
            curves[node * 3].clear();
        }
        for (m, marker) in extras
            .get("markers")
            .optional_list()
            .map_err(model_fault)?
            .iter()
            .enumerate()
        {
            let location = format!("{context}.markers[{m}]");
            let time = marker
                .get("time")
                .float()
                .map_err(|w| no("A-model-marker", &location, w))?;
            let tick = quantize(time, hz).ok_or_else(|| {
                no(
                    "A-model-marker",
                    &location,
                    "marker time is outside the clip",
                )
            })?;
            let name = marker
                .get("name")
                .text()
                .map_err(|w| no("A-model-marker", &location, w))?;
            if tick > length || name.is_empty() {
                return Err(no(
                    "A-model-marker",
                    &location,
                    "marker needs a name and a time within the clip",
                ));
            }
            sim = sim.marker(tick, name);
        }
        let simulation = sim.finish().map_err(|_| {
            no(
                "A-model-clip",
                &context,
                "simulation content fails clip validation",
            )
        })?;
        #[cfg(debug_assertions)]
        {
            budget.allocated += name.len() + std::mem::size_of::<BakedAnimation>();
        }
        out.push(BakedAnimation {
            name: name.into(),
            length,
            curves,
            simulation,
        });
    }
    Ok(out)
}

fn times(
    json: &Json,
    bin: &[u8],
    sampler: &Json,
    hz: u32,
    location: &str,
) -> Result<(Vec<u32>, u32)> {
    let index = sampler
        .get("input")
        .index()
        .map_err(|w| no("A-model-keys", location, w))?;
    let location = format!("{location}.accessors[{index}]");
    let input = Accessor::read(json, bin, index).map_err(|w| no("A-model-keys", &location, w))?;
    if input.kind != 5126 || input.components != 1 {
        return Err(no("A-model-keys", &location, "times must be float SCALAR"));
    }
    if sampler.get("interpolation").text().ok() == Some("CUBICSPLINE") && input.count < 2 {
        return Err(no(
            "A-model-cubic-count",
            &location,
            "a cubic sampler needs at least two keys; add a key or use step or linear interpolation",
        ));
    }
    if input.count > exact_game_asset::model::MAX_BYTES / 56 {
        return Err(no(
            "A-model-keys",
            &location,
            "key count exceeds the model record bound",
        ));
    }
    let mut ticks = Vec::with_capacity(input.count);
    let mut previous = -1.0;
    for i in 0..input.count {
        let location = format!("{location}.keys[{i}]");
        let t = input
            .component(i, 0)
            .map_err(|w| no("A-model-keys", &location, w))?;
        let tick = quantize(t, hz).ok_or_else(|| {
            no(
                "A-model-keys",
                &location,
                "time is not finite or outside 0..65535 ticks",
            )
        })?;
        if t <= previous || ticks.last().is_some_and(|last| *last >= tick) {
            return Err(no(
                "A-model-key-order",
                &location,
                "times must increase and remain distinct when rounded to ticks",
            ));
        }
        previous = t;
        ticks.push(tick);
    }
    let length = (f64::from(previous) * f64::from(hz)).ceil().max(1.0);
    if length > 65535.0 {
        return Err(no(
            "A-model-keys",
            &location,
            "clip length exceeds 65535 ticks",
        ));
    }
    Ok((ticks, length as u32))
}
fn quantize(time: f32, hz: u32) -> Option<u32> {
    let t = f64::from(time) * f64::from(hz);
    (time.is_finite() && (0.0..=65535.0).contains(&t)).then_some((t + 0.5).floor() as u32)
}
fn named(k: CurveKey) -> Key {
    Key {
        tick: k.tick,
        value: k.value,
        interp: match k.interpolation {
            0 => Interp::Step,
            1 => Interp::Linear,
            _ => Interp::Cubic {
                out: k.out,
                into: k.into,
            },
        },
    }
}

fn output_kind(a: Accessor<'_>) -> bool {
    a.kind == 5126 || (a.components == 4 && a.normalized && (5120..=5123).contains(&a.kind))
}

#[cfg(all(test, debug_assertions))]
#[path = "../tests/common/motion_limits.rs"]
mod limits;
