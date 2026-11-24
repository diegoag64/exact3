//! The bake (LLP 1183.004 K17, K18): a verdict with no refusal written as the
//! bundle a build resolves. Each scene is expanded with its includes and their
//! parameters, so its only holes are references; each prefab keeps its
//! parameter holes, its root's references and its keyed paths below the root;
//! each table its rows by key. Every schema the bundle holds is carried as a
//! save's header encodes it.

use crate::scene::{CheckedPart, PartKind};
use crate::value::{Checked, Hole as Written};
use crate::{Desc, Verdict, ROWS_HELD};
use exact_game_core::authoring::Node;
use exact_game_core::data::{
    encode, fnv1a, Cap, Enum, Field, Reader, Record, Shape, Variant, Writer,
};
use exact_game_scene::{Bundle, Hole, KeyPath, Node as Made, Part, Row, Schema, Source, Table};
use std::collections::{BTreeMap, HashMap};

/// The bundle of a verdict with no refusal. Refused: a verdict with one; and a
/// bundle whose rows, includes expanded, would hold past [`ROWS_HELD`] bytes,
/// charged with checked arithmetic before any row is written, or whose
/// encoding would pass [`exact_game_scene::HELD`].
pub fn bake(desc: &Desc, verdict: &Verdict) -> Result<Bundle, String> {
    baked(desc, verdict, Bake::default(), ROWS_HELD)
}

/// [`bake`] under a ceiling of `held` bytes of rows, for the check of the charge.
#[doc(hidden)]
pub fn bake_within(desc: &Desc, verdict: &Verdict, held: u64) -> Result<Bundle, String> {
    baked(desc, verdict, Bake::default(), held)
}

/// [`bake`] with each scene node's key path kept as text, as a prefab's is: a
/// bake that writes more than its law allows, for the check that must refuse it.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn bake_seeded(desc: &Desc, verdict: &Verdict) -> Result<Bundle, String> {
    let texts = Bake {
        texts: true,
        ..Bake::default()
    };
    baked(desc, verdict, texts, ROWS_HELD)
}

/// [`bake_within`] charging a part's own values and not the copies its
/// includes expand to, as the check charges its source: a bake that writes
/// past its ceiling, for the check that must refuse it.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn bake_uncharged(desc: &Desc, verdict: &Verdict, held: u64) -> Result<Bundle, String> {
    let uncharged = Bake {
        uncharged: true,
        ..Bake::default()
    };
    baked(desc, verdict, uncharged, held)
}

/// How a bake is broken on purpose: none, in a bake a tool runs.
#[derive(Clone, Copy, Default)]
struct Bake {
    texts: bool,
    uncharged: bool,
}

fn baked(desc: &Desc, verdict: &Verdict, seed: Bake, held: u64) -> Result<Bundle, String> {
    if !verdict.diagnostics.is_empty() {
        return Err("the check refused the content: nothing is baked".into());
    }
    let mut b = Baker {
        desc,
        parts: &verdict.parts,
        by_name: HashMap::new(),
        schemas: BTreeMap::new(),
        seed,
        charged: 0,
        held,
    };
    for (i, p) in verdict.parts.iter().enumerate() {
        if p.kind != PartKind::Table {
            b.by_name.insert(p.name.as_str(), i);
        }
    }
    let mut parts = Vec::new();
    let mut tables = Vec::new();
    for (i, p) in verdict.parts.iter().enumerate() {
        match p.kind {
            PartKind::Table => tables.push(b.table(p)?),
            _ => parts.push(b.part(i)?),
        }
    }
    let index: HashMap<u64, u16> = b.schemas.keys().zip(0..).map(|(id, i)| (*id, i)).collect();
    let mut parts: Vec<Part> = parts
        .into_iter()
        .map(|(mut part, columns): (Part, Vec<u64>)| {
            for (row, column) in part.rows.iter_mut().zip(columns) {
                row.column = index[&column];
            }
            part
        })
        .collect();
    parts.sort_by_key(|p| p.id);
    tables.sort_by_key(|t| t.row);
    let bundle = Bundle {
        format: exact_game_scene::FORMAT,
        hz: desc.hz(),
        schemas: b.schemas.into_values().collect(),
        parts,
        tables,
    };
    match encode(&bundle).len() {
        n if n > exact_game_scene::HELD => Err(format!(
            "the bundle would be {n} bytes, past {}, the ceiling of a bundle; write fewer or smaller values",
            exact_game_scene::HELD
        )),
        _ => Ok(bundle),
    }
}

struct Baker<'a> {
    desc: &'a Desc,
    parts: &'a [CheckedPart],
    by_name: HashMap<&'a str, usize>,
    /// Sorted by id, as the bundle holds them.
    schemas: BTreeMap<u64, Schema>,
    seed: Bake,
    /// The bytes of rows charged, and the ceiling they may reach.
    charged: u64,
    held: u64,
}

/// A value being baked: its bytes, and each hole with its offset in them.
#[derive(Default)]
struct Val {
    bytes: Vec<u8>,
    holes: Vec<(u32, Vec<u32>, Source)>,
}

/// An expansion of a part: its entities' nodes, its root's, the nodes and
/// expansions its keys name, the parameter record it was included with (in the
/// expansion that includes it), and whether it is the prefab being baked.
struct Inst<'a> {
    part: usize,
    nodes: Vec<u32>,
    root: Option<u32>,
    keys: HashMap<&'a str, Target>,
    env: Option<(usize, &'a Checked)>,
    own: bool,
}

#[derive(Clone, Copy)]
enum Target {
    Node(u32),
    Inst(usize),
}

/// What an expansion has made: each node, the expansion and entity it is, and
/// a prefab's keyed paths below its root.
struct Expansion<'a> {
    insts: Vec<Inst<'a>>,
    nodes: Vec<(Made, usize, u32)>,
    paths: Vec<KeyPath>,
}

impl<'a> Baker<'a> {
    /// A carried schema's id: a column's, or a listed record's from its node.
    fn carry(&mut self, id: u64, node: u32) -> u64 {
        let desc = self.desc;
        self.schemas.entry(id).or_insert_with(|| {
            let mut w = Writer::new();
            shape(desc, node).encode(&mut w);
            Schema {
                id,
                shape: w.into_bytes(),
            }
        });
        id
    }

    fn record_id(&self, node: u32) -> u64 {
        let Node::Record(id, ..) = self.desc.node(node) else {
            unreachable!("a record")
        };
        *id
    }

    /// A scene or prefab, and each row's column id, which indexes the schemas
    /// once every schema is known.
    fn part(&mut self, i: usize) -> Result<(Part, Vec<u64>), String> {
        let p = &self.parts[i];
        let prefab = p.kind == PartKind::Prefab;
        let params = p.node.map_or(0, |n| self.record_id(n));
        if let Some(n) = p.node {
            self.carry(params, n);
        }
        let mut made = Expansion {
            insts: Vec::new(),
            nodes: Vec::new(),
            paths: Vec::new(),
        };
        self.expand(&mut made, i, None, "", "", None, prefab);
        self.charge(&made, &p.name)?;
        let (mut rows, mut holes, mut columns) = (Vec::new(), Vec::new(), Vec::new());
        for n in 0..made.nodes.len() {
            let (_, inst, e) = made.nodes[n];
            made.nodes[n].0.first = rows.len() as u32;
            let entity = &self.parts[made.insts[inst].part].entities[e as usize];
            for (column, checked) in &entity.components {
                let node = self
                    .desc
                    .description
                    .columns
                    .iter()
                    .find(|c| c.id == *column);
                let node = node.and_then(|c| c.node).expect("a checked column");
                self.carry(*column, node);
                let val = self.value(&made, inst, checked, 0);
                for (_, path, source) in val.holes {
                    let row = rows.len() as u32;
                    holes.push(Hole { row, path, source });
                }
                columns.push(*column);
                rows.push(Row {
                    column: 0,
                    bytes: val.bytes,
                });
            }
            made.nodes[n].0.count = entity.components.len() as u16;
        }
        let part = Part {
            id: fnv1a(p.name.as_bytes()),
            prefab,
            params,
            nodes: made.nodes.into_iter().map(|(n, ..)| n).collect(),
            paths: made.paths,
            rows,
            holes,
        };
        Ok((part, columns))
    }

    /// Charges the rows part `name` expands to, before any is written: each
    /// component's literal and each parameter field spliced into it, each time
    /// an include copies it. Refused past the ceiling, and on overflow.
    fn charge(&mut self, made: &Expansion, name: &str) -> Result<(), String> {
        let mut charged = Some(self.charged);
        for &(_, inst, e) in &made.nodes {
            if self.seed.uncharged && inst != 0 {
                continue;
            }
            let entity = &self.parts[made.insts[inst].part].entities[e as usize];
            for (_, checked) in &entity.components {
                let size = self.size(made, inst, checked.bytes.len(), &checked.holes);
                charged = charged.zip(size).and_then(|(a, b)| a.checked_add(b));
            }
            if charged.is_none_or(|c| c > self.held) {
                break;
            }
        }
        match charged.filter(|c| *c <= self.held) {
            Some(c) => {
                self.charged = c;
                Ok(())
            }
            None => Err(format!(
                "`{name}` expands to more bytes of rows than a bundle holds, past {}, the ceiling of what a check's values hold; include its large prefabs fewer times, or write smaller values",
                self.held
            )),
        }
    }

    /// The bytes [`Baker::value`] writes for a value of `len` bytes with
    /// `holes`, in expansion `inst`: each parameter it is included with spliced.
    fn size(&self, made: &Expansion, inst: usize, len: usize, holes: &[Written]) -> Option<u64> {
        let Some((outer, record)) = made.insts[inst].env else {
            return Some(len as u64);
        };
        let mut n = len as u64;
        for hole in holes {
            let Written::Param { tag, .. } = hole else {
                continue;
            };
            let found = record.fields.iter().find(|f| f.tag == *tag);
            let (bytes, holes) = found.map_or(((0, record.bytes.len() as u32), (0, 0)), |f| {
                (f.bytes, f.holes)
            });
            let held = &record.holes[holes.0 as usize..holes.1 as usize];
            let field = self.size(made, outer, (bytes.1 - bytes.0) as usize, held)?;
            n = n.checked_add(field)?;
        }
        Some(n)
    }

    /// Makes the nodes of part `i` under `parent`, its keys under `prefix`, and
    /// returns its expansion. `own` is the prefab being baked, whose holes stay.
    #[allow(clippy::too_many_arguments)]
    fn expand(
        &self,
        made: &mut Expansion<'a>,
        i: usize,
        parent: Option<u32>,
        prefix: &str,
        key: &str,
        env: Option<(usize, &'a Checked)>,
        own: bool,
    ) -> usize {
        let p = &self.parts[i];
        let at = made.insts.len();
        made.insts.push(Inst {
            part: i,
            nodes: Vec::new(),
            root: None,
            keys: HashMap::new(),
            env,
            own,
        });
        let mut uses = p.uses.iter().peekable();
        for e in 0..=p.entities.len() as u32 {
            while let Some(u) = uses.next_if(|u| u.before == e) {
                let under = u
                    .parent
                    .map_or(parent, |e| Some(made.insts[at].nodes[e as usize]));
                let t = self.by_name[u.part.as_str()];
                let path = format!("{prefix}{}", u.key);
                let env = u.record.as_ref().map(|r| (at, r));
                let inner = self.expand(made, t, under, &format!("{path}/"), &path, env, false);
                made.insts[at].keys.insert(&u.key, Target::Inst(inner));
            }
            let Some(entity) = p.entities.get(e as usize) else {
                break;
            };
            let n = made.nodes.len() as u32;
            let parent = entity
                .parent
                .map_or(parent, |e| Some(made.insts[at].nodes[e as usize]));
            let root = e == 0 && p.kind == PartKind::Prefab;
            let path = match (root, &entity.key) {
                (true, _) => Some(key.to_string()).filter(|k| !k.is_empty()),
                (false, Some(k)) => Some(format!("{prefix}{k}")),
                (false, None) => None,
            };
            let key = match (made.insts[0].own || self.seed.texts, path) {
                (true, Some(path)) => {
                    made.paths.push(KeyPath {
                        node: n,
                        path: path.into_bytes(),
                    });
                    None
                }
                (_, path) => path.map(|p| fnv1a(p.as_bytes())),
            };
            made.nodes.push((
                Made {
                    key,
                    parent: parent.unwrap_or(u32::MAX),
                    first: 0,
                    count: 0,
                },
                at,
                e,
            ));
            let inst = &mut made.insts[at];
            inst.nodes.push(n);
            inst.root = inst.root.or(root.then_some(n));
            if let Some(k) = &entity.key {
                inst.keys.insert(k, Target::Node(n));
            }
        }
        at
    }

    /// A checked value in expansion `inst`: each reference resolved to the node
    /// it names, each parameter spliced from the record the expansion was
    /// included with, or kept where it is the prefab being baked. Each hole's
    /// path drops its first `drop` steps: a field's value is placed from it.
    fn value(&self, made: &Expansion, inst: usize, checked: &Checked, drop: usize) -> Val {
        let mut out = Val::default();
        let mut last = 0;
        for (hole, &at) in checked.holes.iter().zip(&checked.offsets) {
            out.bytes
                .extend_from_slice(&checked.bytes[last..at as usize]);
            last = at as usize;
            let here = out.bytes.len() as u32;
            match hole {
                Written::Ref { path, to } => {
                    let source = self.target(made, inst, to.as_deref());
                    out.holes.push((here, path[drop..].to_vec(), source));
                }
                Written::Param { path, tag } => match made.insts[inst].env {
                    None => out
                        .holes
                        .push((here, path[drop..].to_vec(), Source::Param(*tag))),
                    Some((outer, record)) => {
                        let field = self.field(made, outer, record, *tag);
                        out.bytes.extend_from_slice(&field.bytes);
                        for (at, inner, source) in field.holes {
                            let path = path[drop..].iter().chain(&inner).copied().collect();
                            out.holes.push((here + at, path, source));
                        }
                    }
                },
            }
        }
        out.bytes.extend_from_slice(&checked.bytes[last..]);
        out
    }

    /// The value of field `tag` of a parameter record, resolved in the expansion
    /// that wrote it, its holes' paths from the field.
    fn field(&self, made: &Expansion, inst: usize, record: &Checked, tag: u32) -> Val {
        let found = record.fields.iter().find(|f| f.tag == tag);
        let (bytes, holes) = found.map_or(((0, record.bytes.len() as u32), (0, 0)), |f| {
            (f.bytes, f.holes)
        });
        let (a, b) = (bytes.0 as usize, bytes.1 as usize);
        let (h, k) = (holes.0 as usize, holes.1 as usize);
        let sub = Checked {
            bytes: record.bytes[a..b].to_vec(),
            holes: record.holes[h..k].to_vec(),
            offsets: record.offsets[h..k].iter().map(|o| o - a as u32).collect(),
            fields: Vec::new(),
        };
        self.value(made, inst, &sub, 1)
    }

    /// The node a reference names from expansion `inst`: `@` its root.
    fn target(&self, made: &Expansion, mut inst: usize, to: Option<&str>) -> Source {
        let Some(path) = to else {
            return match made.insts[inst].own {
                true => Source::Root,
                false => Source::Node(made.insts[inst].root.expect("a prefab's root")),
            };
        };
        let mut found = Target::Inst(inst);
        for key in path.split('/') {
            let Target::Inst(i) = found else {
                unreachable!("a checked reference crosses includes alone")
            };
            inst = i;
            found = made.insts[inst].keys[key];
        }
        match found {
            Target::Node(n) => Source::Node(n),
            Target::Inst(i) => Source::Node(made.insts[i].root.expect("a prefab's root")),
        }
    }

    fn table(&mut self, p: &CheckedPart) -> Result<Table, String> {
        let node = p.node.expect("a checked table's row type");
        let row = self.record_id(node);
        self.carry(row, node);
        let mut keyed: Vec<(u64, usize)> = p
            .rows
            .iter()
            .map(|(k, _)| fnv1a(k.as_bytes()))
            .zip(0..)
            .collect();
        keyed.sort_unstable();
        let mut order = vec![0u32; keyed.len()];
        let (mut at, mut rows) = (Vec::new(), Vec::new());
        for (i, (_, authored)) in keyed.iter().enumerate() {
            order[*authored] = i as u32;
            at.push(rows.len() as u32);
            rows.extend_from_slice(&p.rows[*authored].1.bytes);
        }
        self.charged = self.charged.saturating_add(rows.len() as u64);
        if self.charged > self.held {
            let held = self.held;
            return Err(format!("the tables hold more bytes of rows than a bundle holds, past {held}; write fewer rows"));
        }
        Ok(Table {
            row,
            keys: keyed.iter().map(|(k, _)| *k).collect(),
            at,
            order,
            rows,
        })
    }
}

/// The wire shape of a description's node, as a save's header holds it.
pub fn shape(desc: &Desc, node: u32) -> Shape {
    let fields = |members: &[exact_game_core::authoring::Member]| {
        let field = |m: &exact_game_core::authoring::Member| Field {
            tag: m.tag,
            name: "",
            shape: shape(desc, m.node),
            default: None,
        };
        members.iter().map(field).collect()
    };
    match desc.node(node) {
        Node::Leaf(kind) => Shape::decode(&mut Reader::new(&[*kind])).expect("a leaf's kind"),
        Node::Str(_) => Shape::Str(Cap::NONE),
        Node::Seq { item, .. } => Shape::Seq(Box::new(shape(desc, *item)), Cap::NONE),
        Node::Array { item, n } => Shape::Array(Box::new(shape(desc, *item)), *n),
        Node::Option(item) => Shape::Option(Box::new(shape(desc, *item))),
        Node::Record(id, _, _, members) => Shape::Record(Record {
            id: *id,
            name: "",
            fields: fields(members),
        }),
        Node::Enum(id, _, variants) => Shape::Enum(Enum {
            id: *id,
            name: "",
            variants: (variants.iter())
                .map(|v| match desc.node(v.node) {
                    Node::Record(.., members) => Variant {
                        tag: v.tag,
                        name: "",
                        fields: fields(members),
                    },
                    _ => unreachable!("a variant names a record"),
                })
                .collect(),
        }),
    }
}
