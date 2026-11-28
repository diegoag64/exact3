//! Parts as K4 to K8 and K13 (LLP 1183.004) check them: each component found and
//! writable, its value checked; keys unique in their part at any depth; paths with
//! one segment per include, and two with one id refused; references resolved in
//! reach, to an entity a spawn makes; includes known and acyclic, each with its
//! parameter record, nested within [`INCLUDE_DEPTH`] and expanding within
//! [`EXPANSION`]; one root a prefab; tables of listed row types; and two names
//! with one id refused wherever a bundle looks one up. No walk recurses on what
//! an author may make deep but a part's entities, which the parser bounds.

use crate::desc::Desc;
use crate::lex::lex;
use crate::near::{nearest, some_of, Near};
use crate::parse::{is_key, key_fix, parse, Entity, Item, Kind, Name, Part, Value, V};
use crate::value::{Checked, Ctx};
use crate::{Diagnostic, Fault, Pos, Seed, Seeds, Verdict, Work};
use crate::{EXPANSION, INCLUDE_DEPTH, PATHS_HELD};
use exact_game_core::authoring::{Form, Node, Role, Sort};
use exact_game_core::data::fnv1a;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    Scene,
    Prefab,
    Table,
    Looks,
}

/// A part as checked: its entities in creation order with their components'
/// values, its keyed paths in creation order with includes expanded (relative,
/// for a prefab), and a table's rows.
#[derive(Clone, Debug)]
pub struct CheckedPart {
    pub kind: PartKind,
    pub name: String,
    pub entities: Vec<CheckedEntity>,
    pub paths: Vec<String>,
    pub rows: Vec<(String, Checked)>,
    pub uses: Vec<CheckedUse>,
    /// A prefab's parameter record's node, or a table's row type's.
    pub node: Option<u32>,
}

/// An include: its key, its part's name, the entity it is under, how many of its
/// part's entities come before it, and its parameter record where it takes one.
#[derive(Clone, Debug)]
pub struct CheckedUse {
    pub key: String,
    pub part: String,
    pub parent: Option<u32>,
    pub before: u32,
    pub record: Option<Checked>,
}

#[derive(Clone, Debug)]
pub struct CheckedEntity {
    pub key: Option<String>,
    pub parent: Option<u32>,
    /// Each component's column id and value.
    pub components: Vec<(u64, Checked)>,
}

/// What a scene or a prefab holds that its includers and references read. Maps
/// are looked up and never iterated.
struct Info {
    file: usize,
    at: Pos,
    name: String,
    kind: PartKind,
    params: Result<u32, &'static str>,
    /// Each key: its text, where it is written, the include it names if any, and
    /// the list of siblings it is written among.
    keys: Vec<(String, Pos, Option<usize>, u32)>,
    /// The first key of each text, by text.
    by_key: HashMap<String, usize>,
    /// Each include: its key, the part it names (none where it names none, or
    /// closes a cycle), and where.
    uses: Vec<(String, Option<usize>, Pos)>,
    /// Creation order: a keyed entity's path in its part, or an include.
    order: Vec<Step>,
    refs: Vec<(Pos, Option<String>, String)>,
    /// The entities its own text writes; with its includes', what it makes.
    entities: u64,
    made: u64,
    /// The longest chain of includes under it, and the include that makes most.
    depth: u32,
    widest: Option<usize>,
    /// Refused for its includes' depth or what it expands to, or including a
    /// part refused so: not expanded, and its references not resolved.
    refused: bool,
    /// Its keyed paths with includes expanded, in creation order, each with
    /// where it is written in this part; and what they hold.
    paths: Vec<(String, Pos)>,
    held: u64,
}

enum Step {
    Key(String, Pos),
    Use(usize),
}

/// Why a reference does not resolve: what to say, the nearest key, and the
/// include whose paths are the ones to offer, where it names one: its path and
/// the part it includes.
type Unresolved = (String, Option<String>, Option<(String, usize)>);

struct Checker<'a> {
    desc: &'a Desc,
    seeds: Seeds,
    faults: Vec<(usize, Pos, Fault)>,
    infos: Vec<Info>,
    /// Each scene and prefab, by name.
    names: HashMap<String, usize>,
    levels: u32,
    values: u64,
    near: &'a Near,
    nodes: Cell<u64>,
    /// What every part's paths hold so far, as [`PATHS_HELD`] counts it.
    held: u64,
    /// Each asset handle written: its file, place, path and kind.
    assets: Vec<(usize, Pos, String, u8)>,
}

/// Two names with one id, refused at the second (K-key-id).
fn one_id(first: &str, second: &str, label: String) -> Fault {
    let id = fnv1a(first.as_bytes());
    let message = format!("`{first}` and `{second}` have one id, {id:#018x}");
    let fault = Fault::new("K-key-id", message, format!("rename `{second}`"));
    fault.expected("names whose ids differ").at(label)
}

pub fn check(desc: &Desc, files: &[(String, String)], seeds: Seeds) -> Verdict {
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by(|a, b| files[*a].0.cmp(&files[*b].0));
    let bytes = files.iter().map(|(_, text)| text.len() as u64).sum();
    let near = Near::new(bytes, seeds);
    let mut c = Checker {
        desc,
        seeds,
        faults: Vec::new(),
        infos: Vec::new(),
        names: HashMap::new(),
        levels: 0,
        values: 0,
        near: &near,
        nodes: Cell::new(0),
        held: 0,
        assets: Vec::new(),
    };
    let (mut parsed, mut tokens, mut joined) = (Vec::new(), 0, 0);
    for (n, &i) in order.iter().enumerate() {
        let mut faults = Vec::new();
        let lexed = lex(&files[i].1, &mut faults, seeds);
        tokens += lexed.len() as u64;
        let (parts, bytes) = parse(lexed, &mut faults, seeds);
        joined += bytes;
        c.faults
            .extend(faults.into_iter().map(|(pos, f)| (n, pos, f)));
        parsed.extend(parts.into_iter().map(|p| (n, p)));
    }
    let declared = c.declare(&parsed);
    let mut out = Vec::new();
    let mut at = vec![usize::MAX; c.infos.len()];
    let mut tables = HashMap::new();
    for ((file, part), info) in parsed.iter().zip(declared) {
        match (&part.kind, info) {
            (Kind::Table(ty) | Kind::Looks(ty), _) => {
                out.push(c.table(*file, part, ty, &mut tables))
            }
            (_, Some(i)) => {
                at[i] = out.len();
                out.push(c.part(i, part));
            }
            (_, None) => {}
        }
    }
    let post = c.cycles();
    c.expand(&post);
    for i in 0..c.infos.len() {
        c.references(i);
        c.key_ids(i);
    }
    for i in 0..c.infos.len() {
        let paths = std::mem::take(&mut c.infos[i].paths);
        out[at[i]].paths = paths.into_iter().map(|(p, _)| p).collect();
    }
    let work = Work {
        tokens,
        values: c.values,
        probes: c.near.probes(),
        nodes: c.nodes.get(),
        near: c.near.spent(),
        joined,
    };
    let mut diagnostics: Vec<Diagnostic> = c
        .faults
        .into_iter()
        .map(|(file, pos, fault)| Diagnostic {
            file: files[order[file]].0.clone(),
            pos,
            fault,
        })
        .collect();
    diagnostics.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
    #[cfg(debug_assertions)]
    if seeds.has(crate::Seed::FirstOnly) {
        diagnostics.truncate(1);
    }
    let mut assets: Vec<crate::Handle> = (c.assets.into_iter())
        .map(|(file, pos, path, kind)| crate::Handle {
            file: files[order[file]].0.clone(),
            pos,
            path,
            kind,
        })
        .collect();
    assets.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
    Verdict {
        digest: desc.digest,
        diagnostics,
        parts: out,
        work,
        assets,
    }
}

impl Checker<'_> {
    fn fail(&mut self, file: usize, pos: Pos, fault: Fault) {
        self.faults.push((file, pos, fault));
    }

    fn probe(&self, n: u64) {
        self.near.probe(n);
    }

    fn visit(&self) {
        self.nodes.set(self.nodes.get() + 1);
    }

    /// Names every scene and prefab, with its parameter record, before any is
    /// checked, so an include can be checked where it is written; each part's
    /// index in `infos`, or none for a table and a part refused here. Scenes and
    /// prefabs share one namespace of ids (K7, K21).
    fn declare(&mut self, parsed: &[(usize, Part)]) -> Vec<Option<usize>> {
        let mut ids: HashMap<u64, usize> = HashMap::new();
        let mut declared = Vec::new();
        for (file, part) in parsed {
            let name = &part.name.text;
            let (kind, params) = match &part.kind {
                Kind::Table(_) | Kind::Looks(_) => {
                    declared.push(None);
                    continue;
                }
                Kind::Scene => (PartKind::Scene, Err("a scene has no parameters")),
                Kind::Prefab(None) => (
                    PartKind::Prefab,
                    Err("the prefab declares no parameter record"),
                ),
                Kind::Prefab(Some(ty)) => match self.desc.tool(Role::Params, &ty.text, self.near) {
                    Ok((node, _)) => (PartKind::Prefab, Ok(node)),
                    Err(fault) => {
                        self.fail(*file, ty.at, fault.at(format!("prefab {name}")));
                        (
                            PartKind::Prefab,
                            Err("the prefab's parameter record is unknown"),
                        )
                    }
                },
            };
            self.probe(2);
            let id = fnv1a(name.as_bytes());
            let unchecked = self.seeds.has(Seed::IdsInScenesAlone);
            let other = ids.get(&id).filter(|_| !unchecked);
            let refused = match (self.names.contains_key(name), other) {
                (true, _) => Some(Fault::new(
                    "K-use",
                    format!("`{name}` names two scenes or prefabs"),
                    "give each scene and prefab a name of its own".into(),
                )),
                (false, Some(&other)) => {
                    let label = format!("scene or prefab {name}");
                    Some(one_id(&self.infos[other].name, name, label))
                }
                (false, None) => None,
            };
            if let Some(fault) = refused {
                self.fail(*file, part.name.at, fault);
                declared.push(None);
                continue;
            }
            let index = self.infos.len();
            ids.insert(id, index);
            self.names.insert(name.clone(), index);
            declared.push(Some(index));
            self.infos.push(Info {
                file: *file,
                at: part.name.at,
                name: name.clone(),
                kind,
                params,
                keys: Vec::new(),
                by_key: HashMap::new(),
                uses: Vec::new(),
                order: Vec::new(),
                refs: Vec::new(),
                entities: 0,
                made: 0,
                depth: 0,
                widest: None,
                refused: false,
                paths: Vec::new(),
                held: 0,
            });
        }
        declared
    }

    fn label(&self, i: usize) -> String {
        let info = &self.infos[i];
        format!(
            "{} {}",
            ["scene", "prefab"][(info.kind == PartKind::Prefab) as usize],
            info.name
        )
    }

    fn part(&mut self, i: usize, part: &Part) -> CheckedPart {
        let mut out = CheckedPart {
            kind: self.infos[i].kind,
            name: part.name.text.clone(),
            entities: Vec::new(),
            paths: Vec::new(),
            rows: Vec::new(),
            uses: Vec::new(),
            node: self.infos[i].params.ok(),
        };
        if out.kind == PartKind::Prefab {
            self.root(i, part);
        }
        let mut labels = vec![self.label(i)];
        self.walk(i, &part.items, None, &mut labels, "", &mut out);
        self.infos[i].entities = out.entities.len() as u64;
        out
    }

    /// A prefab has one root, an `entity` with no key (K-prefab-root).
    fn root(&mut self, i: usize, part: &Part) {
        let file = self.infos[i].file;
        let refuse = |me: &mut Self, at: Pos, message: &str, fix: &str| {
            let fault = Fault::new("K-prefab-root", message.into(), fix.into());
            let fault = fault.expected("one `entity`, with no key, under the prefab");
            me.fail(file, at, fault.at(me.label(i)));
        };
        match &part.items[..] {
            [] => refuse(
                self,
                part.name.at,
                "the prefab has no root",
                "write one `entity` under it",
            ),
            [Item::Entity(e)] => {
                if let Some(key) = &e.key {
                    refuse(
                        self,
                        key.at,
                        "a prefab's root takes the key it is spawned under",
                        "write `entity` with no key",
                    );
                }
            }
            [first, rest @ ..] => {
                let at = |item: &Item| match item {
                    Item::Entity(e) => e.at,
                    Item::Use(u) => u.name.at,
                };
                let second = rest.first().map_or(at(first), at);
                let (at, message) = match first {
                    Item::Use(u) => (u.name.at, "a prefab's root is an `entity`, not an include"),
                    _ => (second, "the prefab has two roots"),
                };
                refuse(
                    self,
                    at,
                    message,
                    "write one `entity` as its root, and the rest under it",
                );
            }
        }
    }

    /// Whether `key` is written already in part `i`: one probe of its map, or
    /// under a seed a scan of every key or of its siblings', each comparison a
    /// probe.
    fn taken(&self, i: usize, key: &str, level: u32) -> bool {
        let info = &self.infos[i];
        #[cfg(debug_assertions)]
        if self.seeds.has(crate::Seed::KeysPerLevel) || self.seeds.has(crate::Seed::LinearKeyScan) {
            let per_level = self.seeds.has(crate::Seed::KeysPerLevel);
            self.probe(info.keys.len() as u64);
            let same =
                |k: &(String, Pos, Option<usize>, u32)| k.0 == key && (!per_level || k.3 == level);
            return info.keys.iter().any(same);
        }
        let _ = level;
        self.probe(1);
        info.by_key.contains_key(key)
    }

    /// Claims a key in a part: unique at any depth, or among its siblings alone
    /// under the seed.
    fn claim(&mut self, i: usize, key: &Name, include: Option<usize>, level: u32) -> bool {
        let file = self.infos[i].file;
        if !is_key(&key.text, self.seeds) {
            let fix = &key_fix();
            self.fail(
                file,
                key.at,
                Fault::syntax(&format!("the key `{}`", key.text), fix),
            );
            return false;
        }
        if self.taken(i, &key.text, level) {
            let message = format!("the key `{}` is used twice in {}", key.text, self.label(i));
            let fault = Fault::new(
                "K-key-twice",
                message,
                "give each entity and include its own key".into(),
            );
            let fault = fault.expected("a key unique in the part, at any depth");
            self.fail(
                file,
                key.at,
                fault.at(format!("{} > {}", self.label(i), key.text)),
            );
            return false;
        }
        self.probe(1);
        let info = &mut self.infos[i];
        let at = info.keys.len();
        info.by_key.entry(key.text.clone()).or_insert(at);
        info.keys.push((key.text.clone(), key.at, include, level));
        true
    }

    fn walk(
        &mut self,
        i: usize,
        items: &[Item],
        parent: Option<u32>,
        labels: &mut Vec<String>,
        chain: &str,
        out: &mut CheckedPart,
    ) {
        self.levels += 1;
        let level = self.levels;
        for item in items {
            self.visit();
            match item {
                Item::Entity(e) => {
                    let label = e
                        .key
                        .as_ref()
                        .map_or(format!("entity (line {})", e.at.line), |k| k.text.clone());
                    let key = e.key.as_ref().filter(|k| self.claim(i, k, None, level));
                    let path = key.map_or(String::new(), |k| k.text.clone());
                    #[cfg(debug_assertions)]
                    let joined = self.seeds.has(crate::Seed::ParentInPath) && !chain.is_empty();
                    #[cfg(debug_assertions)]
                    let path = match joined && key.is_some() {
                        true => format!("{chain}/{path}"),
                        false => path,
                    };
                    if let Some(k) = key {
                        self.infos[i].order.push(Step::Key(path.clone(), k.at));
                    }
                    let index = out.entities.len() as u32;
                    labels.push(label);
                    let components = self.components(i, e, labels);
                    let key = key.map(|k| k.text.clone());
                    out.entities.push(crate::CheckedEntity {
                        key,
                        parent,
                        components,
                    });
                    let chain = if path.is_empty() {
                        chain.to_string()
                    } else {
                        path
                    };
                    self.walk(i, &e.children, Some(index), labels, &chain, out);
                    labels.pop();
                }
                Item::Use(u) => {
                    let record = self.include(i, u, labels, level);
                    out.uses.push(crate::CheckedUse {
                        key: u.key.text.clone(),
                        part: u.name.text.clone(),
                        parent,
                        before: out.entities.len() as u32,
                        record,
                    });
                }
            }
        }
    }

    fn components(&mut self, i: usize, e: &Entity, labels: &[String]) -> Vec<(u64, Checked)> {
        let (desc, file) = (self.desc, self.infos[i].file);
        let mut out: Vec<(u64, Checked)> = Vec::new();
        let at = labels.join(" > ");
        for (ty, value) in &e.components {
            let column = match desc.component(&ty.text, self.near) {
                Ok(column) => column,
                Err(fault) => {
                    self.fail(file, ty.at, fault.at(format!("{at} > {}", ty.text)));
                    continue;
                }
            };
            let short = &column.short;
            let refuse = |me: &mut Self, id: &'static str, message: String, fix: &str| {
                let expected = ["each component once", "a saved component the game writes"];
                let fault = Fault::new(id, message, fix.into()).at(format!("{at} > {short}"));
                me.fail(
                    file,
                    ty.at,
                    fault.expected(expected[(id == "K-not-writable") as usize]),
                );
            };
            let writer = match (column.sort, column.node) {
                (Sort::Look, _) => Some("a look, which `present` writes"),
                (Sort::Derived | Sort::DerivedByEngine, _) => {
                    Some("derived, and computed from saved state")
                }
                (Sort::SavedByEngine, _) => Some("saved, and written by the engine alone"),
                (_, None) => Some("described with no shape"),
                _ => None,
            };
            if let Some(why) = writer {
                refuse(
                    self,
                    "K-not-writable",
                    format!("`{short}` is {why}"),
                    "write the saved components the game writes, which it follows from",
                );
                continue;
            }
            self.probe(out.len() as u64);
            if out.iter().any(|(id, _)| *id == column.id) {
                refuse(
                    self,
                    "K-component-twice",
                    format!("`{short}` is written twice on this entity"),
                    "write it once",
                );
                continue;
            }
            let Some(node) = column.node else { continue };
            let empty = Value {
                at: ty.at,
                span: (0, 0),
                v: V::Record(Vec::new()),
            };
            let value = value.as_ref().unwrap_or(&empty);
            let mut ctx = Ctx::new(desc, self.infos[i].params, self.near);
            ctx.at = format!("{at} > ");
            let mut checked = Checked::default();
            ctx.value(node, "", value, &mut short.clone(), &mut checked);
            let held = ctx.held(ty.at, short, &checked);
            self.absorb(i, ctx);
            if held {
                out.push((column.id, checked));
            }
        }
        out
    }

    fn absorb(&mut self, i: usize, ctx: Ctx) {
        let file = self.infos[i].file;
        self.values += ctx.visited;
        self.faults
            .extend(ctx.faults.into_iter().map(|(pos, f)| (file, pos, f)));
        self.infos[i].refs.extend(ctx.refs);
        let held = ctx.assets.into_iter().map(|(pos, p, k)| (file, pos, p, k));
        self.assets.extend(held);
    }

    /// `use NAME KEY [record]`: the part it names, and its parameter record.
    fn include(
        &mut self,
        i: usize,
        u: &crate::parse::Use,
        labels: &[String],
        level: u32,
    ) -> Option<Checked> {
        let (desc, file) = (self.desc, self.infos[i].file);
        self.probe(1);
        let target = self.names.get(&u.name.text).copied();
        let at = labels.join(" > ");
        let index = self.infos[i].uses.len();
        if self.claim(i, &u.key, Some(index), level) {
            self.infos[i].order.push(Step::Use(index));
        }
        self.infos[i]
            .uses
            .push((u.key.text.clone(), target, u.name.at));
        let Some(t) = target else {
            let near = nearest(
                &u.name.text,
                self.infos.iter().map(|x| x.name.as_str()),
                self.near,
            );
            let message = format!("no scene or prefab is named `{}`", u.name.text);
            let fault = Fault::new(
                "K-use",
                message,
                "include a scene or prefab the content declares".into(),
            );
            let names = self.infos.iter().map(|x| format!("`{}`", x.name));
            let fault = fault.expected(some_of(names, self.infos.len()));
            self.fail(
                file,
                u.name.at,
                fault.at(format!("{at} > {}", u.key.text)).nearest(near),
            );
            return None;
        };
        let here = format!("{at} > {} ({})", u.key.text, self.label(t));
        let Some(params) = self.infos[t]
            .params
            .ok()
            .filter(|_| self.infos[t].kind == PartKind::Prefab)
        else {
            if let Some(record) = &u.record {
                let message = format!("{} takes no parameter record", self.label(t));
                let fault = Fault::new("K-use", message, "leave the record out".into());
                self.fail(file, record.at, fault.at(here));
            }
            return None;
        };
        let empty = Value {
            at: u.key.at,
            span: (0, 0),
            v: V::Record(Vec::new()),
        };
        let record = u.record.as_ref().unwrap_or(&empty);
        let mut ctx = Ctx::new(desc, self.infos[i].params, self.near);
        ctx.at = format!("{here} > ");
        let (short, mut checked) = (desc.short(params), Checked::default());
        ctx.value(params, "", record, &mut short.to_string(), &mut checked);
        ctx.held(record.at, short, &checked);
        for (_, fault) in &mut ctx.faults {
            if fault.id == "K-field-missing" {
                fault.id = "K-param";
            }
        }
        self.absorb(i, ctx);
        Some(checked)
    }

    /// A table: its row type listed, a record of named fields, the only table of
    /// its id; each key once and of an id of its own; each row's value.
    fn table(
        &mut self,
        file: usize,
        part: &Part,
        ty: &Name,
        tables: &mut HashMap<u64, (String, String)>,
    ) -> CheckedPart {
        let look = matches!(part.kind, Kind::Looks(_));
        let role = if look { Role::Look } else { Role::Row };
        let mut out = CheckedPart {
            kind: if look {
                PartKind::Looks
            } else {
                PartKind::Table
            },
            name: ty.text.clone(),
            entities: Vec::new(),
            paths: Vec::new(),
            rows: Vec::new(),
            uses: Vec::new(),
            node: None,
        };
        let label = format!("{} of {}", if look { "looks" } else { "table" }, ty.text);
        let (node, listed) = match self.desc.tool(role, &ty.text, self.near) {
            Ok((node, path)) => (node, path.to_string()),
            Err(fault) => {
                self.fail(file, ty.at, fault.at(label));
                return out;
            }
        };
        out.node = Some(node);
        let refuse = |me: &mut Self, at: Pos, message: String, fix: &str| {
            me.fail(
                file,
                at,
                Fault::new("K-table", message, fix.into())
                    .at(label.clone())
                    .expected("one table of each record type, each key once"),
            );
        };
        let Node::Record(id, _, Form::Named, _) = self.desc.node(node) else {
            refuse(
                self,
                ty.at,
                format!("`{}` is not a record of named fields", ty.text),
                "list a record as the row type",
            );
            return out;
        };
        self.probe(1);
        let unchecked = self.seeds.has(Seed::IdsInScenesAlone);
        match tables
            .get(id)
            .filter(|(same, _)| *same == listed || !unchecked)
        {
            Some((same, _)) if *same == listed => {
                let message = format!("a second table of `{}`", ty.text);
                refuse(
                    self,
                    ty.at,
                    message,
                    "use a second row type, or a prefix on keys",
                );
                return out;
            }
            Some((_, other)) => {
                let message = format!("`{other}` and `{}` have one id, {id:#018x}", ty.text);
                refuse(
                    self,
                    ty.at,
                    message,
                    "give one of the row types another name",
                );
                return out;
            }
            None => {
                tables.insert(*id, (listed, ty.text.clone()));
            }
        }
        let mut keys: HashSet<&str> = HashSet::new();
        let mut ids: HashMap<u64, &str> = HashMap::new();
        for (r, (key, value)) in part.rows.iter().enumerate() {
            if self.row_key_taken(&keys, &part.rows[..r], &key.text) {
                refuse(
                    self,
                    key.at,
                    format!("the key `{}` is used twice in the table", key.text),
                    "give each row its own key",
                );
                continue;
            }
            if !is_key(&key.text, self.seeds) {
                let fix = &key_fix();
                self.fail(
                    file,
                    key.at,
                    Fault::syntax(&format!("the key `{}`", key.text), fix),
                );
                continue;
            }
            self.probe(2);
            keys.insert(&key.text);
            let id = fnv1a(key.text.as_bytes());
            if let Some(first) = ids.get(&id).filter(|_| !unchecked) {
                let fault = one_id(first, &key.text, format!("{label} > {}", key.text));
                self.fail(file, key.at, fault);
                continue;
            }
            ids.insert(id, &key.text);
            let mut ctx = Ctx::new(self.desc, Err("a table row has no parameters"), self.near);
            (ctx.at, ctx.tables) = (format!("{label} > {} > ", key.text), true);
            let mut checked = Checked::default();
            ctx.value(node, "", value, &mut ty.text.clone(), &mut checked);
            let held = ctx.held(key.at, &ty.text, &checked);
            self.values += ctx.visited;
            self.faults
                .extend(ctx.faults.into_iter().map(|(pos, f)| (file, pos, f)));
            let named = ctx.assets.into_iter().map(|(pos, p, k)| (file, pos, p, k));
            self.assets.extend(named);
            if held {
                out.rows.push((key.text.clone(), checked));
            }
        }
        out
    }

    /// Whether a row's key is taken: one probe of the table's keys, or under the
    /// seed a scan of the rows `before` it, each comparison a probe.
    fn row_key_taken(&self, keys: &HashSet<&str>, before: &[(Name, Value)], key: &str) -> bool {
        #[cfg(debug_assertions)]
        if self.seeds.has(crate::Seed::LinearKeyScan) {
            self.probe(before.len() as u64);
            return before.iter().any(|(k, _)| k.text == key);
        }
        let _ = before;
        self.probe(1);
        keys.contains(key)
    }

    /// Refuses each include that closes a cycle, naming its chain (K-use), and
    /// takes it out of the graph: a walk from each part not yet seen, each part
    /// entered once and each include followed once. The parts in the order the
    /// walk leaves them, each after every part it includes.
    fn cycles(&mut self) -> Vec<usize> {
        #[cfg(debug_assertions)]
        if self.seeds.has(Seed::CyclesByPath) {
            self.cycles_by_path();
        }
        let n = self.infos.len();
        let (mut state, mut open_at) = (vec![0u8; n], vec![0usize; n]);
        let (mut post, mut found) = (Vec::with_capacity(n), Vec::new());
        for start in 0..n {
            if state[start] != 0 {
                continue;
            }
            state[start] = 1;
            let mut stack = vec![(start, 0usize)];
            while let Some((i, u)) = stack.pop() {
                let Some((_, target, _)) = self.infos[i].uses.get(u) else {
                    state[i] = 2;
                    post.push(i);
                    continue;
                };
                stack.push((i, u + 1));
                self.visit();
                let Some(t) = *target else { continue };
                match state[t] {
                    0 => {
                        (state[t], open_at[t]) = (1, stack.len());
                        stack.push((t, 0));
                    }
                    1 => {
                        let (from, to) = (open_at[t], stack.len());
                        let whole = self.seeds.has(Seed::ChainCollected) || to - from < 8;
                        let shown = match whole {
                            true => (from..to).collect(),
                            false => [from, from + 1, from + 2, from + 3, to - 2, to - 1].to_vec(),
                        };
                        let mut names: Vec<&str> = Vec::with_capacity(shown.len() + 1);
                        for s in shown {
                            self.visit();
                            names.push(&self.infos[stack[s].0].name);
                        }
                        names.push(&self.infos[t].name);
                        found.push((i, u, chain(&names, to - from + 1)));
                    }
                    _ => {}
                }
            }
        }
        for (i, u, chain) in found {
            let (file, at) = (self.infos[i].file, self.infos[i].uses[u].2);
            self.infos[i].uses[u].1 = None;
            let message = format!("the includes form a cycle: {chain}");
            let fault = Fault::new(
                "K-use",
                message,
                "include no part that includes this one".into(),
            );
            self.fail(file, at, fault.at(self.label(i)));
        }
        post
    }

    /// Under the seed, every path of includes followed from every part, as a
    /// search for cycles by enumeration would: each include on each path a visit.
    #[cfg(debug_assertions)]
    fn cycles_by_path(&self) {
        fn from(c: &Checker, i: usize, stack: &mut Vec<usize>) {
            for (_, target, _) in &c.infos[i].uses {
                c.visit();
                let Some(t) = *target else { continue };
                if !stack.contains(&t) {
                    stack.push(t);
                    from(c, t, stack);
                    stack.pop();
                }
            }
        }
        for start in 0..self.infos.len() {
            from(self, start, &mut vec![start]);
        }
    }

    /// Each part's depth of includes and what it makes, from its includes', in
    /// the order the cycle walk left them: refused past [`INCLUDE_DEPTH`] at the
    /// include that passes it, and past [`EXPANSION`] by name, before any path is
    /// written. Then each part's paths, from its includes' paths, once.
    fn expand(&mut self, post: &[usize]) {
        for &i in post {
            let (mut depth, mut made, mut refused) = (0, self.infos[i].entities, false);
            let mut widest = None;
            for u in 0..self.infos[i].uses.len() {
                let (key, target, at) = &self.infos[i].uses[u];
                let Some(t) = *target else { continue };
                self.visit();
                let inner = &self.infos[t];
                if widest.is_none_or(|w: usize| inner.made >= self.infos[w].made) {
                    widest = Some(t);
                }
                refused |= inner.refused;
                let d = inner.depth + 1;
                if d > INCLUDE_DEPTH
                    && !self.seeds.has(Seed::IncludeDepthUnchecked)
                    && !inner.refused
                {
                    let message = format!(
                        "`{key}` includes {}, which nests includes {} deep: past {INCLUDE_DEPTH}, the ceiling of a chain of includes",
                        self.label(t),
                        inner.depth
                    );
                    let fault = Fault::new(
                        "K-use",
                        message,
                        "include a part whose includes nest less deep".into(),
                    );
                    let fault =
                        fault.expected(format!("includes nested at most {INCLUDE_DEPTH} deep"));
                    let (file, at) = (self.infos[i].file, *at);
                    self.fail(file, at, fault.at(format!("{} > {key}", self.label(i))));
                    refused = true;
                }
                depth = depth.max(d);
                made = made.saturating_add(self.infos[t].made);
            }
            self.infos[i].widest = widest;
            if made > EXPANSION && !refused && !self.seeds.has(Seed::ExpansionUnchecked) {
                let message = format!(
                    "{} makes {made} entities with its includes expanded: past {EXPANSION}, the ceiling of what one part makes; the includes that multiply are {}",
                    self.label(i),
                    self.widest(i)
                );
                let fault = Fault::new(
                    "K-use",
                    message,
                    "include fewer parts, or spawn the rest from Rust".into(),
                );
                let fault = fault.expected(format!("at most {EXPANSION} entities"));
                let (file, at) = (self.infos[i].file, self.infos[i].at);
                self.fail(file, at, fault.at(self.label(i)));
                refused = true;
            }
            let info = &mut self.infos[i];
            (info.depth, info.made, info.refused) = (depth, made, refused);
            let held = self.held.saturating_add(self.hold(i));
            if held > PATHS_HELD && !refused && !self.seeds.has(Seed::PathsUnbounded) {
                let message = format!(
                    "{} holds {} bytes of paths with its includes expanded, and the parts before it {}: past {PATHS_HELD}, the ceiling of what every part's paths hold",
                    self.label(i),
                    held - self.held,
                    self.held
                );
                let fix = "include fewer parts of keyed entities, or spawn the rest from Rust";
                let fault = Fault::new("K-use", message, fix.into());
                let fault = fault.expected(format!("at most {PATHS_HELD} bytes of paths"));
                let (file, at) = (self.infos[i].file, self.infos[i].at);
                self.fail(file, at, fault.at(self.label(i)));
                self.infos[i].refused = true;
            }
            self.infos[i].paths = self.paths(i);
            self.infos[i].held = self.hold(i);
            self.held = self.held.saturating_add(self.infos[i].held);
        }
    }

    /// What part `i`'s paths would hold, as [`PATHS_HELD`] counts it, from its
    /// own keys and its includes' paths, before any is written.
    fn hold(&self, i: usize) -> u64 {
        let info = &self.infos[i];
        let mut held = 0u64;
        for step in &info.order {
            let (key, t) = match step {
                Step::Key(path, _) => {
                    held = held.saturating_add(32 + path.len() as u64);
                    continue;
                }
                Step::Use(u) => (&info.uses[*u].0, info.uses[*u].1),
            };
            let Some(t) = t.filter(|_| !info.refused) else {
                continue;
            };
            let inner = &self.infos[t];
            let root = (inner.kind == PartKind::Prefab) as u64 * (32 + key.len() as u64);
            let under = (inner.paths.len() as u64).saturating_mul(1 + key.len() as u64);
            held = held.saturating_add(root + under).saturating_add(inner.held);
        }
        held
    }

    /// The chain of includes from part `i` down which most entities are made:
    /// at each part, the include that makes the most.
    fn widest(&self, i: usize) -> String {
        let mut names = vec![self.infos[i].name.as_str()];
        let mut at = i;
        while let Some(t) = match self.seeds.has(Seed::WidestScanned) {
            true => self.infos[at]
                .uses
                .iter()
                .filter_map(|u| u.1.inspect(|_| self.visit()))
                .max_by_key(|t| self.infos[*t].made),
            false => self.infos[at].widest,
        } {
            self.visit();
            names.push(&self.infos[t].name);
            at = t;
        }
        chain(&names, names.len())
    }

    /// The paths part `i` reaches, with where each is written in it: its own
    /// keys, and each include's under its key, in creation order. An include of
    /// a prefab reaches its key, the prefab's root; one of a scene does not. A
    /// part refused reaches its own keys alone.
    fn paths(&self, i: usize) -> Vec<(String, Pos)> {
        let info = &self.infos[i];
        let mut out = Vec::new();
        for step in &info.order {
            self.visit();
            match step {
                Step::Key(path, at) => out.push((path.clone(), *at)),
                Step::Use(u) => {
                    let (key, target, at) = &info.uses[*u];
                    let Some(t) = target.filter(|_| !info.refused) else {
                        continue;
                    };
                    if self.infos[t].kind == PartKind::Prefab {
                        out.push((key.clone(), *at));
                    }
                    for (p, _) in &self.infos[t].paths {
                        self.visit();
                        out.push((format!("{key}/{p}"), *at));
                    }
                }
            }
        }
        out
    }

    /// Refuses two paths with one id in what one spawn of a scene makes (K-key-id).
    fn key_ids(&mut self, i: usize) {
        if self.infos[i].kind != PartKind::Scene {
            return;
        }
        let paths = std::mem::take(&mut self.infos[i].paths);
        let mut seen: HashMap<u64, usize> = HashMap::new();
        for (n, (path, at)) in paths.iter().enumerate() {
            self.probe(1);
            let id = fnv1a(path.as_bytes());
            match seen.get(&id) {
                Some(&first) if paths[first].0 != *path => {
                    let label = format!("{} > {path}", self.label(i));
                    let fault = one_id(&paths[first].0, path, label);
                    let fault = fault.expected("paths whose ids differ");
                    self.fail(self.infos[i].file, *at, fault);
                }
                Some(_) => {}
                None => {
                    seen.insert(id, n);
                }
            }
        }
        self.infos[i].paths = paths;
    }

    /// Resolves each reference a part's values hold, in the part (K5). A part
    /// refused for its includes resolves none: its paths are not expanded.
    fn references(&mut self, i: usize) {
        if self.infos[i].refused {
            return;
        }
        let refs = std::mem::take(&mut self.infos[i].refs);
        for (at, path, shown) in &refs {
            let refused = match path {
                None if self.infos[i].kind == PartKind::Prefab => continue,
                None => Some((
                    "`@` alone names a prefab's root, and a scene has none".to_string(),
                    None,
                    None,
                )),
                Some(path) => self.resolve(i, path).err(),
            };
            if let Some((message, near, under)) = refused {
                let (paths, under) = match &under {
                    Some((u, t)) => (&self.infos[*t].paths, Some(u.as_str())),
                    None => (&self.infos[i].paths, None),
                };
                let reach = paths.iter().map(|(p, _)| match under {
                    Some(u) => format!("`{u}/{p}`"),
                    None => format!("`{p}`"),
                });
                self.probe(paths.len().min(8) as u64);
                let expected = match (paths.is_empty(), under) {
                    (false, _) => some_of(reach, paths.len()),
                    (true, Some(u)) => format!("a key under `{u}`, and it has none"),
                    (true, None) => "a key in reach, and the part has none".into(),
                };
                let fault = Fault::new("K-ref", message, "name a key in reach".into());
                let fault = fault.expected(expected);
                let fault = fault.at(shown.clone()).nearest(near);
                self.fail(self.infos[i].file, *at, fault);
            }
        }
        self.infos[i].refs = refs;
    }

    /// Follows a reference's path from part `i`, one segment a step, through the
    /// includes its segments name.
    fn resolve(&self, i: usize, path: &str) -> Result<(), Unresolved> {
        let (mut part, mut rest, mut walked) = (i, path, String::new());
        let near = |part: usize, word: &str, walked: &str| {
            let reach = self.infos[part].paths.iter().map(|(p, _)| p.as_str());
            nearest(word, reach, self.near).map(|n| format!("{walked}{n}"))
        };
        loop {
            let (first, more) = rest
                .split_once('/')
                .map_or((rest, None), |(a, b)| (a, Some(b)));
            self.probe(1);
            let info = &self.infos[part];
            let found = info.by_key.get(first).map(|k| &info.keys[*k]);
            let Some((_, _, include, _)) = found else {
                let message = format!("no key `{rest}` is in reach of {}", self.label(part));
                return Err((message, near(part, rest, &walked), None));
            };
            let target = include.and_then(|u| info.uses[u].1);
            let Some(more) = more else {
                let scene = |t: &usize| self.infos[*t].kind == PartKind::Scene;
                let rooted = self.seeds.has(Seed::SceneIncludeRoot);
                return match target.filter(|t| scene(t) && !rooted) {
                    Some(t) => {
                        let message = format!(
                            "`{first}` includes {}, which has no root: a spawn makes no entity at `{first}`",
                            self.label(t)
                        );
                        Err((message, None, Some((format!("{walked}{first}"), t))))
                    }
                    None => Ok(()),
                };
            };
            let Some(t) = target else {
                let message = format!("`{first}` is not an include, so no key is under it");
                return Err((message, near(part, more, &walked), None));
            };
            let _ = write!(walked, "{first}/");
            (part, rest) = (t, more);
        }
    }
}

/// A chain of `whole` parts as a refusal names it: `a > b > a`, or with more
/// than eight, the first four and the last three of `names` around an ellipsis.
fn chain(names: &[&str], whole: usize) -> String {
    match whole > 8 {
        true => {
            let (head, tail) = (&names[..4], &names[names.len() - 3..]);
            format!("{} > … > {}", head.join(" > "), tail.join(" > "))
        }
        false => names.join(" > "),
    }
}
