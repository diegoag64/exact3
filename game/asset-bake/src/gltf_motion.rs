//! The model's hierarchy, palette bindings and influence stream.

use crate::gltf::{geometry, model_fault, nodes, BakedModel};
use crate::gltf_accessor::Accessor;
use crate::gltf_json::Json;
use crate::Fault;
use exact_game_asset::animation::{self, Binding, Joint, Motion, RigNode, Weights};
use exact_game_asset::model::{ModelRecord, NONE};
use exact_game_asset::skeleton::Matrix;
use exact_game_core::math::{Pose, Quat, Vec3};

type Result<T> = std::result::Result<T, Fault>;

pub(crate) fn no(code: &'static str, location: &str, why: &str) -> Fault {
    Fault::new(
        code,
        format!("{location}: {why}"),
        "correct the indexed glTF item and bake again",
    )
}

pub(crate) fn build(json: &Json, bin: &[u8], path: &str, hz: u32) -> Result<BakedModel> {
    let result = build_inner(json, bin, path, hz);
    result.map_err(|mut e| {
        e.message = format!("{path}: {}", e.message);
        e
    })
}
fn build_inner(json: &Json, bin: &[u8], path: &str, hz: u32) -> Result<BakedModel> {
    preflight(json)?;
    let (base_nodes, _, sources) = nodes(json, true).map_err(model_fault)?;
    let source_nodes = json.get("nodes").list().map_err(model_fault)?;
    let mut rig = Vec::new();
    for (i, n) in base_nodes.iter().enumerate() {
        let source = sources[i];
        let item = &source_nodes[source];
        let name = if item.get("name").absent() {
            ""
        } else {
            item.get("name").text().map_err(model_fault)?
        };
        let rest = rest(item, n.matrix)
            .map_err(|why| no("A-model-pose", &format!("nodes[{source}]"), why))?;
        rig.push(RigNode {
            parent: n.parent,
            source: source as u32,
            name,
            rest,
        });
    }
    let skins = json.get("skins").optional_list().map_err(model_fault)?;
    let mut skin_nodes = Vec::new();
    let mut all = Vec::<(u32, Matrix)>::new();
    for (s, skin) in skins.iter().enumerate() {
        let context = format!("skins[{s}]");
        let list = skin
            .get("joints")
            .list()
            .map_err(|w| no("A-model-skin", &context, w))?;
        if list.is_empty() || list.len() > 256 {
            return Err(no(
                "A-model-joint-limit",
                &context,
                "a skin needs 1 to 256 joints",
            ));
        }
        let binds = if skin.get("inverseBindMatrices").absent() {
            None
        } else {
            let index = skin
                .get("inverseBindMatrices")
                .index()
                .map_err(model_fault)?;
            let a = Accessor::read(json, bin, index).map_err(|w| {
                no(
                    "A-model-bind",
                    &format!("{context}.inverseBindMatrices accessors[{index}]"),
                    w,
                )
            })?;
            if a.kind != 5126 || a.components != 16 || a.count < list.len() {
                return Err(no(
                    "A-model-bind",
                    &context,
                    "inverse binds must contain at least one float MAT4 per joint",
                ));
            }
            Some(a)
        };
        let mut mapped = Vec::<(u32, Matrix)>::new();
        for (j, item) in list.iter().enumerate() {
            let index = item.index().map_err(model_fault)?;
            let node = sources.iter().position(|n| *n == index).ok_or_else(|| {
                no(
                    "A-model-joint",
                    &format!("{context}.joints[{j}] nodes[{index}]"),
                    "joint is outside the selected model",
                )
            })? as u32;
            if mapped.iter().any(|j| j.0 == node) {
                return Err(no(
                    "A-model-joint",
                    &format!("{context}.joints[{j}]"),
                    "duplicate joint",
                ));
            }
            let matrix = if let Some(a) = binds {
                let mut v = [0.0; 16];
                for (k, out) in v.iter_mut().enumerate() {
                    *out = a
                        .component(j, k)
                        .map_err(|w| no("A-model-bind", &format!("{context}.joints[{j}]"), w))?;
                }
                if [v[3], v[7], v[11], v[15]] != [0.0, 0.0, 0.0, 1.0] {
                    return Err(no("A-model-bind", &context, "inverse bind is not affine"));
                }
                Matrix(std::array::from_fn(|r| {
                    std::array::from_fn(|c| v[c * 4 + r])
                }))
            } else {
                Matrix::IDENTITY
            };
            if !all.contains(&(node, matrix)) {
                if all.len() == 256 {
                    return Err(no(
                        "A-model-joint-limit",
                        &format!("{context}.joints[{j}] nodes[{index}]"),
                        "the model exceeds 256 distinct node and inverse bind pairs",
                    ));
                }
                all.push((node, matrix));
            }
            mapped.push((node, matrix));
        }
        skin_nodes.push(mapped);
    }
    all.sort_by_key(|j| j.0);
    let mut joints = Vec::new();
    for (node, inverse_bind) in &all {
        let mut p = rig[*node as usize].parent;
        let mut parent = NONE;
        while p != NONE {
            if let Some(j) = all.iter().position(|j| j.0 == p) {
                parent = j as u32;
                break;
            }
            p = rig[p as usize].parent;
        }
        joints.push(Joint {
            node: *node,
            parent,
            inverse_bind: *inverse_bind,
        });
    }
    let meshes = json.get("meshes").list().map_err(model_fault)?;
    let mut mesh_skin = vec![None; meshes.len()];
    for source in &sources {
        let n = &source_nodes[*source];
        if n.get("mesh").absent() {
            continue;
        }
        let mesh = n.get("mesh").index().map_err(model_fault)?;
        let slot = mesh_skin.get_mut(mesh).ok_or_else(|| {
            no(
                "A-model-mesh",
                &format!("nodes[{source}].mesh[{mesh}]"),
                "missing mesh",
            )
        })?;
        let skin = n.get("skin").index_or(NONE as usize).map_err(model_fault)?;
        if skin != NONE as usize && skin >= skins.len() {
            return Err(no(
                "A-model-skin",
                &format!("nodes[{source}].skin[{skin}]"),
                "missing skin",
            ));
        }
        if slot.is_some_and(|s| s != skin) {
            return Err(no(
                "A-model-skin-conflict",
                &format!("meshes[{mesh}] nodes[{source}]"),
                "one mesh names different skins",
            ));
        }
        *slot = Some(skin);
    }
    let (mut baked, part_nodes) = geometry(json, bin, path, true).map_err(model_fault)?;
    let g = ModelRecord::read(&baked.record).map_err(|_| model_fault("invalid geometry"))?;
    let (mut bindings, mut weights, mut part) = (Vec::new(), Vec::new(), 0);
    for (node_index, source) in sources.iter().enumerate() {
        let n = &source_nodes[*source];
        if n.get("mesh").absent() {
            continue;
        }
        let mesh = n.get("mesh").index().map_err(model_fault)?;
        for (primitive, p) in meshes[mesh]
            .get("primitives")
            .list()
            .map_err(model_fault)?
            .iter()
            .enumerate()
        {
            let context = format!("meshes[{mesh}].primitives[{primitive}]");
            let attrs = p.get("attributes");
            let skin = mesh_skin[mesh].unwrap_or(NONE as usize);
            let first = if skin == NONE as usize {
                if !attrs.get("JOINTS_0").absent() || !attrs.get("WEIGHTS_0").absent() {
                    return Err(no(
                        "A-model-influences",
                        &context,
                        "joint attributes require a skin on the mesh node",
                    ));
                }
                NONE
            } else {
                let accessor = |name| -> Result<Accessor<'_>> {
                    let index = attrs
                        .get(name)
                        .index()
                        .map_err(|w| no("A-model-influences", &context, w))?;
                    Accessor::read(json, bin, index).map_err(|w| {
                        no(
                            "A-model-influences",
                            &format!("{context} accessors[{index}]"),
                            w,
                        )
                    })
                };
                let ja = accessor("JOINTS_0")?;
                let wa = accessor("WEIGHTS_0")?;
                let vertices = g
                    .part(part)
                    .ok_or_else(|| model_fault("missing part"))?
                    .vertices[1] as usize;
                if ![5121, 5123].contains(&ja.kind)
                    || ja.normalized
                    || ja.components != 4
                    || ja.count != vertices
                    || wa.components != 4
                    || wa.count != vertices
                    || !(wa.kind == 5126 || ([5121, 5123].contains(&wa.kind) && wa.normalized))
                {
                    return Err(no(
                        "A-model-influences",
                        &context,
                        "use matching VEC4 joint and weight accessors",
                    ));
                }
                let first = weights.len() as u32;
                for v in 0..vertices {
                    let location = format!("{context}.vertices[{v}]");
                    let indices = ja
                        .vector(v)
                        .map_err(|w| no("A-model-joint", &location, w))?;
                    let values = wa
                        .vector(v)
                        .map_err(|w| no("A-model-weights", &location, w))?;
                    let mut mapped = [0; 4];
                    for (k, j) in indices.into_iter().enumerate() {
                        let pair = skin_nodes[skin].get(j as usize).ok_or_else(|| {
                            no(
                                "A-model-joint",
                                &format!("{location}.JOINTS_0[{k}]"),
                                "joint index is past its skin",
                            )
                        })?;
                        mapped[k] =
                            all.iter().position(|a| a == pair).expect("collected joint") as u8;
                    }
                    let sum: f64 = values.iter().copied().map(f64::from).sum();
                    if !values.iter().all(|v| v.is_finite() && *v >= 0.0) || sum <= 0.0 {
                        return Err(no(
                            "A-model-weights",
                            &location,
                            "weights must be finite, nonnegative and have a positive sum",
                        ));
                    }
                    weights.push(Weights {
                        joints: mapped,
                        weights: values.map(|v| (f64::from(v) / sum) as f32),
                    });
                }
                first
            };
            if part_nodes[part as usize] != node_index as u32 {
                return Err(model_fault("part order differs from node order"));
            }
            bindings.push(Binding {
                node: node_index as u32,
                weights: first,
            });
            part += 1;
        }
    }
    let mut roots = vec![NONE; rig.len()];
    for (i, node) in rig.iter().enumerate() {
        roots[i] = if node.parent == NONE {
            i as u32
        } else {
            roots[node.parent as usize]
        };
    }
    let required = bindings
        .iter()
        .filter(|b| b.weights == NONE)
        .map(|b| b.node)
        .chain(weights.iter().flat_map(|w| {
            w.joints
                .into_iter()
                .zip(w.weights)
                .filter(|(_, weight)| *weight > 0.0)
                .map(|(j, _)| joints[j as usize].node)
        }));
    let common_root = required
        .map(|n| roots[n as usize])
        .reduce(|a, b| if a == b { a } else { NONE })
        .unwrap_or(NONE);
    let base_bytes = 40
        + baked.record.len()
        + rig.len() * 56
        + joints.len() * 56
        + bindings.len() * 8
        + weights.len() * 20
        + rig.iter().map(|n| n.name.len()).sum::<usize>();
    let mut budget = crate::gltf_animation::Budget::new(base_bytes);
    let animations = crate::gltf_animation::read(json, bin, &rig, hz, common_root, &mut budget)?;
    let views: Vec<_> = animations
        .iter()
        .map(|a| animation::Animation {
            name: &a.name,
            length: a.length,
            curves: &a.curves,
        })
        .collect();
    baked.record = animation::write(
        &baked.record,
        Motion {
            nodes: &rig,
            joints: &joints,
            clips: &views,
            bindings: &bindings,
            weights: &weights,
        },
    )
    .map_err(|e| no("A-model-record", "model", e.code()))?;
    baked.clips = animations.into_iter().map(|a| a.simulation).collect();
    Ok(baked)
}

fn preflight(json: &Json) -> Result<()> {
    for (m, mesh) in json
        .get("meshes")
        .list()
        .map_err(model_fault)?
        .iter()
        .enumerate()
    {
        if !mesh.get("weights").absent() {
            return Err(no(
                "A-model-morph",
                &format!("meshes[{m}]"),
                "morph targets are unsupported",
            ));
        }
        for (p, prim) in mesh
            .get("primitives")
            .list()
            .map_err(model_fault)?
            .iter()
            .enumerate()
        {
            let context = format!("meshes[{m}].primitives[{p}]");
            if !prim.get("targets").absent() {
                return Err(no(
                    "A-model-morph",
                    &context,
                    "morph targets are unsupported",
                ));
            }
            if let Json::Object(attrs) = prim.get("attributes") {
                if attrs.iter().any(|(k, _)| {
                    (k.starts_with("JOINTS_") && k != "JOINTS_0")
                        || (k.starts_with("WEIGHTS_") && k != "WEIGHTS_0")
                }) {
                    return Err(no(
                        "A-model-influences",
                        &context,
                        "at most four influences per vertex",
                    ));
                }
            }
        }
    }
    for (i, n) in json
        .get("nodes")
        .list()
        .map_err(model_fault)?
        .iter()
        .enumerate()
    {
        if !n.get("weights").absent() {
            return Err(no(
                "A-model-morph",
                &format!("nodes[{i}]"),
                "morph weights are unsupported",
            ));
        }
    }
    Ok(())
}

fn rest(n: &Json, m: [f32; 16]) -> crate::gltf_json::Result<Pose> {
    if n.get("matrix").absent() {
        let t = n.get("translation").floats([0.0; 3])?;
        let s = n.get("scale").floats([1.0; 3])?;
        let [x, y, z, w] = n.get("rotation").floats([0.0, 0.0, 0.0, 1.0])?;
        return Ok(Pose {
            translation: Vec3::new(t[0], t[1], t[2]),
            rotation: Quat { x, y, z, w }.normalize(),
            scale: Vec3::new(s[0], s[1], s[2]),
        });
    }
    let x = Vec3::new(m[0], m[1], m[2]);
    let y = Vec3::new(m[4], m[5], m[6]);
    let z = Vec3::new(m[8], m[9], m[10]);
    let mut scale = Vec3::new(x.length(), y.length(), z.length());
    if x.cross(y).dot(z) < 0.0 {
        scale.x = -scale.x;
    }
    if scale.x == 0.0 || scale.y == 0.0 || scale.z == 0.0 {
        return Err("export a singular matrix as TRS");
    }
    let p = Pose {
        translation: Vec3::new(m[12], m[13], m[14]),
        rotation: Quat::from_columns(x / scale.x, y / scale.y, z / scale.z),
        scale,
    };
    let rebuilt = Matrix::of(p);
    if (0..3).any(|r| {
        (0..4).any(|c| (rebuilt.0[r][c] - m[c * 4 + r]).abs() > 1e-4 * (1.0 + m[c * 4 + r].abs()))
    }) {
        return Err("node matrix has shear; export a TRS hierarchy");
    }
    Ok(p)
}
