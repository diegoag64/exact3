//! The checked-in ledgers' text: digests, sizes and references, each structure written
//! once. A module's text is not stored; the capture regenerates it (EXACT_SHADER_OUTPUT).
use super::{Census, Digest, Variant, hex, join, short, sources};
use exact_gpu_device::*;
use exact_gpu_manifest::sha256;
use std::collections::BTreeMap;

/// A set of references, by the reference of its sorted, comma-joined members.
#[derive(Default)]
struct Sets(BTreeMap<String, String>);
impl Sets {
    fn of(&mut self, mut members: Vec<String>) -> String {
        members.sort();
        members.dedup();
        let text = members.join(",");
        let id = short(&sha256(text.as_bytes()));
        let old = self.0.insert(id.clone(), text.clone());
        assert!(
            old.is_none_or(|o| o == text),
            "set reference {id} names two sets"
        );
        id
    }
}

/// Every reference names one digest.
fn unique<'a>(kind: &str, digests: impl Iterator<Item = &'a Digest>) {
    let mut seen = BTreeMap::new();
    for d in digests {
        let old = seen.insert(short(d), *d);
        assert!(
            old.is_none_or(|o| o == *d),
            "two {kind} digests share {}",
            short(d)
        );
    }
}

/// A bind group's bindings, each its number, kind and stages: `0uvf` is binding 0, a
/// uniform buffer seen by the vertex and fragment stages.
fn group(bindings: &[BindingLayout]) -> String {
    use BindingKind::*;
    let binding = |b: &BindingLayout| {
        let kind = match b.kind {
            Uniform => "u",
            StorageRead => "s",
            Texture => "t",
            TextureArray => "a",
            DepthTexture => "d",
            Sampler => "p",
            ComparisonSampler => "c",
        };
        let stages = match b.visibility {
            Stages::Vertex => "v",
            Stages::Fragment => "f",
            Stages::VertexFragment => "vf",
        };
        format!("{}{kind}{stages}", b.binding)
    };
    bindings.iter().map(binding).collect::<Vec<_>>().join(" ")
}

fn blend(b: &BlendState) -> String {
    let c = |c: &BlendComponent| format!("{:?}/{:?}/{:?}", c.src, c.dst, c.operation);
    format!("{} {}", c(&b.color), c(&b.alpha))
}

fn descriptor(v: &Variant) -> String {
    let d = &v.desc;
    let vertices = d
        .vertices
        .iter()
        .map(|l| {
            let attributes = l
                .attributes
                .iter()
                .map(|a| format!("{}:{:?}@{}", a.location, a.format, a.offset))
                .collect::<Vec<_>>()
                .join(" ");
            format!("{:?} {} [{attributes}]", l.step, l.stride)
        })
        .collect::<Vec<_>>()
        .join("; ");
    let targets = d
        .targets
        .iter()
        .map(|t| {
            let b = t.blend.as_ref().map_or("replace".into(), blend);
            format!("{:?} {b} mask {}", t.format, t.write_mask)
        })
        .collect::<Vec<_>>()
        .join("; ");
    let depth = d.depth.as_ref().map_or("-".into(), |z| {
        let stencil = if z.stencil == StencilState::default() {
            "no stencil".to_string()
        } else {
            format!("stencil {:?}", z.stencil)
        };
        format!(
            "{:?} write {} {:?} bias {} {:?} {stencil}",
            z.format, z.write, z.compare, z.bias_constant, z.bias_slope
        )
    });
    format!(
        "{}\t{}\tvertices [{vertices}]\ttargets [{targets}]\tdepth {depth}\t{:?} strip {:?} samples {:?} cull {:?} front {:?}",
        v.entry(d.vertex_entry),
        d.fragment_entry.map_or("-", |r| v.entry(r)),
        d.topology,
        d.strip_index,
        d.samples,
        d.cull,
        d.front
    )
}

/// The ledger files' text by name: shaders, pipelines, layouts and sets.
pub struct Ledger {
    pub shaders: String,
    pub pipelines: String,
    pub layouts: String,
    pub sets: String,
}

impl Census {
    pub fn ledger(&self) -> String {
        self.ledgers().shaders
    }

    pub fn ledgers(&self) -> Ledger {
        unique("module", self.0.keys());
        let variants = || self.0.values().flat_map(|m| m.variants.iter());
        unique("descriptor", variants().map(|(id, _)| id));
        unique("layout", variants().flat_map(|(_, v)| v.layouts.keys()));
        let (mut pipelines, mut layouts) = (BTreeMap::new(), BTreeMap::new());
        let mut groups = BTreeMap::new();
        let (mut layout_sets, mut pipeline_sets, mut source_sets) =
            (Sets::default(), Sets::default(), Sets::default());
        let mut shaders = String::new();
        for (digest, m) in &self.0 {
            let mut by_layouts = BTreeMap::new();
            let mut requests = Vec::new();
            for (id, v) in &m.variants {
                pipelines.entry(short(id)).or_insert_with(|| descriptor(v));
                for (l, layout) in &v.layouts {
                    layouts.entry(short(l)).or_insert_with(|| {
                        let refs = layout.groups.iter().map(|g| {
                            let text = group(g);
                            let id = short(&sha256(text.as_bytes()));
                            let old = groups.insert(id.clone(), text.clone());
                            assert!(old.is_none_or(|o| o == text), "group {id} names two");
                            id
                        });
                        refs.collect::<Vec<_>>().join(" ")
                    });
                    if !layout.games.is_empty() {
                        requests.push(format!(
                            "{}~{}@{}",
                            short(id),
                            short(l),
                            join(&layout.games)
                        ));
                    }
                }
                let set = layout_sets.of(v.layouts.keys().map(|l| short(l)).collect());
                by_layouts
                    .entry(set)
                    .or_insert_with(Vec::new)
                    .push(short(id));
            }
            // Each layout set, then the descriptors that use it.
            let members = by_layouts
                .into_iter()
                .map(|(set, descs)| format!("{set}={}", descs.join(" ")))
                .collect();
            let paths = sources::paths(m).split('+').map(str::to_owned).collect();
            requests.sort();
            shaders.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\tsources {}\tpipelines {}\t{}\n",
                hex(digest),
                m.text.len(),
                join(&m.renderers),
                join(&m.cases),
                if m.games.is_empty() {
                    "-".into()
                } else {
                    join(&m.games)
                },
                source_sets.of(paths),
                pipeline_sets.of(members),
                if requests.is_empty() {
                    "-".into()
                } else {
                    requests.join(",")
                }
            ));
        }
        let rows = |map: BTreeMap<String, String>| -> String {
            map.into_iter()
                .map(|(k, v)| format!("{k}\t{v}\n"))
                .collect()
        };
        let mut sets = String::new();
        for (kind, s) in [
            ("layouts", layout_sets),
            ("pipelines", pipeline_sets),
            ("sources", source_sets),
        ] {
            for (id, members) in s.0 {
                sets.push_str(&format!("{kind}\t{id}\t{members}\n"));
            }
        }
        let layouts = groups
            .into_iter()
            .map(|(k, v)| format!("group\t{k}\t{v}\n"))
            .chain(
                layouts
                    .into_iter()
                    .map(|(k, v)| format!("layout\t{k}\t{v}\n")),
            )
            .collect();
        Ledger {
            shaders,
            pipelines: rows(pipelines),
            layouts,
            sets,
        }
    }
}
