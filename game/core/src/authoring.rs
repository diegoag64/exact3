//! The authoring description (LLP 1183.004 K14): what a checker of scenes reads of
//! a game's build, so that it runs no compiler. The logic build exports it through
//! `describe` and `Description::export`; a native program calls them, and a
//! delivery build holds neither. What a game's content names beyond its
//! registration it declares once, as an [`Authored`] list, in every build.

use crate::data;

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
mod command_value;

pub use crate::look_read::{look_bake, LookBake};
pub use data::{LookKind, Row, TableKind, TableRow};

/// A presentation row whose opaque constants belong to its authored listing.
pub trait LookRow: data::LookRow {
    #[doc(hidden)]
    const BAKE: Option<LookBake> = None;
}

/// What a game's content names beyond its registration (LLP 1183.004 K6, K8): its
/// prefabs' parameter records, each with the value a resolve probes it with, and
/// its tables' row types, declared once beside its `components!`. The native
/// export takes their names and shapes from it, and a resolve their decoders and
/// probes; a delivery build that walks it with neither links nothing descriptive.
pub trait Authored {
    /// Names each listed type to `to`, in a fixed order.
    fn list(to: &mut impl Listing);
    /// The checked constants included by this listing, absent during description export.
    const BAKE: Option<LookBake> = None;
    /// Gives the listing's provider for validation when a session is made.
    fn bake() -> Option<LookBake> {
        Self::BAKE
    }
}

/// What an [`Authored`] list is walked with: each type it lists, in order.
pub trait Listing {
    /// A prefab's parameter record, and its probe: the value a resolve fills a
    /// parameter hole with when it validates a bundle (K32). `T::default` where
    /// the type has a `Default`; a value the game states where it has not. The
    /// export reads its shape and never the value.
    fn params<T: data::Data>(&mut self, probe: fn() -> T);
    /// A table's row type, a record of named fields.
    fn rows<T: TableRow>(&mut self);
    /// A session's presentation row, absent from the world's bundle.
    fn looks<T: LookRow>(&mut self);
}

/// A game whose content names no type beyond its registration.
impl Authored for () {
    fn list(_: &mut impl Listing) {}
}

/// One declaration of a game's `assets!` (LLP 1183.006 B2): the constant's name,
/// its kind (1 a picture, 2 a sound), whether it names a sound made in code
/// rather than a file, the path (or the name) its handle is the hash of, the
/// facts it asks for, and the file and line it is written at. The expansion
/// holds them as a constant list, which only the native export reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared {
    pub name: &'static str,
    pub kind: u8,
    pub code: bool,
    pub path: &'static str,
    pub facts: &'static [&'static str],
    pub file: &'static str,
    pub line: u32,
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
pub use described::{
    Asset, Column, Description, Form, Listed, Member, Node, Role, Sort, Tool, FORMAT,
};

/// The description of `G`'s build, with the types `A` lists. Refused, naming the
/// type and the fix: a listed type that is not a record, and a type listed twice
/// in one role.
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
pub fn describe<G: crate::Game, A: Authored>() -> Result<Description, String> {
    let mut description = described::describe::<G, A>(true)?;
    G::finalize_description(&mut description);
    crate::development! { description.check_command_extents()?; }
    Ok(description)
}

/// The description and its export: a native build's, never a delivery's.
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
mod described {
    use super::{Authored, Listing};
    use crate::data::{self, About, Field, Fields, Hasher, Shape, Writer};
    use crate::Data;
    use crate::{By, Game, InputEvent, CHANCE_ID};
    use exact_game_store::Class;

    /// The description's format. A checker refuses a description of another.
    pub const FORMAT: u32 = 2;

    /// Everything a checker reads of a build, in a fixed order: the tick rate, the
    /// chance mix's id, each list's module path, each column, look and resource, the
    /// types listed for tools, and every shape they reach, once, as `nodes`.
    #[derive(Clone, Debug, PartialEq, Data)]
    #[data(name = "exact.authoring.description")]
    pub struct Description {
        pub format: u32,
        pub hz: u32,
        pub chance: u64,
        #[data(owned)]
        pub lists: Vec<Listed>,
        #[data(owned)]
        pub columns: Vec<Column>,
        /// `Args`, the input, then the types an [`Authored`] list names, in its order.
        #[data(owned)]
        pub tools: Vec<Tool>,
        #[data(owned)]
        pub nodes: Vec<Node>,
        /// The game's `assets!` declarations, in their order ([`Description::declare`]).
        #[data(owned)]
        pub assets: Vec<Asset>,
    }

    /// A [`super::Declared`] as a tool reads it.
    #[derive(Clone, Debug, PartialEq, Eq, Data)]
    pub struct Asset {
        #[data(owned)]
        pub name: String,
        pub kind: u8,
        pub code: bool,
        #[data(owned)]
        pub path: String,
        #[data(owned)]
        pub facts: Vec<String>,
        #[data(owned)]
        pub file: String,
        pub line: u32,
    }

    /// A registered list: its id and the module path a scene writes before a type.
    #[derive(Clone, Debug, PartialEq, Data)]
    pub struct Listed {
        pub id: u64,
        #[data(owned)]
        pub path: String,
    }

    /// A column, a look or a resource of the list at `list`: the name its id is the
    /// hash of, the Rust type's name, which a scene writes, and its shape's node
    /// (none for a derived column or a look).
    #[derive(Clone, Debug, PartialEq, Data)]
    pub struct Column {
        pub id: u64,
        pub list: u32,
        #[data(owned)]
        pub name: String,
        #[data(owned)]
        pub short: String,
        pub sort: Sort,
        pub node: Option<u32>,
    }

    /// What a [`Column`] is, and who writes it: the game, or the engine through a
    /// capability's key.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
    pub enum Sort {
        Saved,
        SavedByEngine,
        Derived,
        DerivedByEngine,
        Look,
        Resource,
        Content,
    }

    /// A type listed for tools, what it is for (`Args`, the input, a prefab's
    /// parameter record or a table's row type), and its Rust path, which a scene may
    /// write where two listed types share a name.
    #[derive(Clone, Debug, PartialEq, Eq, Data)]
    pub struct Tool {
        pub role: Role,
        pub node: u32,
        #[data(owned)]
        pub path: String,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
    pub enum Role {
        Args,
        Input,
        Params,
        Row,
        Look,
        /// A required look key: the tool's path is its key, its node the row type.
        LookKey,
        /// One enum of development commands, exported only by development tools.
        Commands,
    }

    /// One shape, with what [`About`] adds. A child is named by its index in `nodes`.
    #[derive(Clone, Debug, PartialEq, Data)]
    pub enum Node {
        /// A leaf, by its kind in a shape's encoding: `bool` 0 to `f64` 10.
        Leaf(u8),
        /// A string, of at most this many bytes when it has a capacity.
        Str(Option<u32>),
        Seq {
            item: u32,
            cap: Option<u32>,
        },
        Array {
            item: u32,
            n: u32,
        },
        Option(u32),
        /// A record: its id, its Rust name and the name its id is the hash of, the
        /// form it is declared in, and its fields.
        Record(
            u64,
            #[data(owned)] Vec<String>,
            Form,
            #[data(owned)] Vec<Member>,
        ),
        /// An enum: its id, its names, and its variants, each naming a record of its
        /// fields.
        Enum(u64, #[data(owned)] Vec<String>, #[data(owned)] Vec<Member>),
        /// A field's editor guidance, pointing at its unchanged value shape.
        Hint {
            node: u32,
            extent: Option<[f64; 2]>,
            step: Option<f64>,
            #[data(owned)]
            group: String,
            #[data(owned)]
            kind: String,
        },
    }

    /// How a record or a variant is written: with named fields, by position, or
    /// alone ([`data::Form`]).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
    pub enum Form {
        Named,
        Positional,
        Unit,
    }

    impl From<data::Form> for Form {
        fn from(form: data::Form) -> Form {
            match form {
                data::Form::Named => Form::Named,
                data::Form::Positional => Form::Positional,
                data::Form::Unit => Form::Unit,
            }
        }
    }

    /// A field or a variant: its tag, name and node, its default's canonical bytes
    /// where it has one, and its unit (`""`, `ticks` or `srgb8`).
    #[derive(Clone, Debug, Default, PartialEq, Data)]
    pub struct Member {
        pub tag: u32,
        #[data(owned)]
        pub name: String,
        pub node: u32,
        pub defaulted: bool,
        #[data(owned)]
        pub default: Vec<u8>,
        #[data(owned)]
        pub unit: String,
    }

    /// The listed types as the export reads them.
    #[derive(Default)]
    struct Tools(Vec<Entry>);

    /// A listed type: its role, its shape and what tools are told of it, and its
    /// Rust path.
    type Entry = (
        Role,
        fn() -> Shape,
        fn() -> About,
        &'static str,
        &'static [&'static str],
    );

    impl Tools {
        fn of<T: data::Data>(&mut self, role: Role) {
            let path = std::any::type_name::<T>();
            self.0.push((role, T::shape, T::about, path, &[]));
        }
    }

    impl Listing for Tools {
        fn params<T: data::Data>(&mut self, _: fn() -> T) {
            self.of::<T>(Role::Params);
        }
        fn rows<T: super::TableRow>(&mut self) {
            self.of::<T>(Role::Row);
        }
        fn looks<T: super::LookRow>(&mut self) {
            self.of::<T>(Role::Look);
            self.0.last_mut().unwrap().4 = T::KEYS;
        }
    }

    const NONE: Fields = Fields {
        form: data::Form::Named,
        fields: &[],
        marked: &data::DESCRIBED,
    };

    /// Refuses a listed type that is not a record, and one listed twice in a role.
    fn eligible(listed: &[Entry]) -> Result<(), String> {
        let what =
            |role: Role| ["", "", "a parameter record", "a row type", "a look row"][role as usize];
        for (role, shape, _, path, _) in &listed[2..] {
            if !matches!(shape(), Shape::Record(_)) {
                return Err(format!(
                    "`{path}` is listed as {} and is not a record; fix: list a record (a struct), or remove it from the game's `authoring::Authored`",
                    what(*role)
                ));
            }
        }
        let mut sorted: Vec<(usize, &str)> = listed[2..]
            .iter()
            .map(|(r, _, _, p, _)| (*r as usize, *p))
            .collect();
        sorted.sort_unstable();
        match sorted.windows(2).find(|w| w[0] == w[1]) {
            Some(w) => Err(format!(
                "`{}` is listed twice as {}; fix: list it once in the game's `authoring::Authored`",
                w[0].1,
                what([Role::Args, Role::Input, Role::Params, Role::Row, Role::Look][w[0].0])
            )),
            None => Ok(()),
        }
    }

    pub(super) fn describe<G: Game, A: Authored>(check: bool) -> Result<Description, String> {
        let reg = G::registration();
        let (lists, columns, nodes, listed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (format, hz, chance) = (FORMAT, reg.hz, CHANCE_ID);
        let mut d = Description {
            format,
            hz,
            chance,
            lists,
            columns,
            tools: listed,
            nodes,
            assets: Vec::new(),
        };
        for (list, i) in reg.lists().iter().zip(0..) {
            d.lists.push(Listed {
                id: list.id.0,
                path: list.path.into(),
            });
            for c in list.columns {
                let shape = (c.kind)(reg.page_rows).shape();
                let node = shape.map(|s| d.node(&s, c.about.map_or(About::Plain, |f| f())));
                let at = 2 * (c.class != Class::Saved) as usize + (c.writer == By::Engine) as usize;
                let sort = [
                    Sort::Saved,
                    Sort::SavedByEngine,
                    Sort::Derived,
                    Sort::DerivedByEngine,
                ];
                d.column(i, c.id, [c.name, c.short], sort[at], node);
            }
            for l in list.looks {
                d.column(i, l.id, [l.name, l.name], Sort::Look, None);
            }
            for r in list.resources {
                let sort = [Sort::Resource, Sort::Content][reg.content.contains(&r.id) as usize];
                let node = d.node(&(r.shape)(), (r.about)());
                d.column(i, r.id, [r.name, r.short], sort, Some(node));
            }
        }
        let mut listed = Tools::default();
        listed.of::<G::Args>(Role::Args);
        listed.of::<InputEvent>(Role::Input);
        A::list(&mut listed);
        if check {
            eligible(&listed.0)?;
            crate::look_rows::Readers::checked::<A>().map_err(|e| e.to_string())?;
        }
        for (role, shape, about, path, keys) in listed.0 {
            let node = d.node(&shape(), about());
            let path = path.into();
            d.tools.push(Tool { role, node, path });
            for key in keys {
                d.tools.push(Tool {
                    role: Role::LookKey,
                    node,
                    path: (*key).into(),
                });
            }
        }
        Ok(d)
    }

    impl Description {
        /// The numeric leaf behind transparent positional records and hints.
        /// Returns none for a nonnumeric shape or an invalid node chain.
        pub fn numeric_kind(&self, mut node: u32) -> Option<u8> {
            for _ in 0..self.nodes.len() {
                match self.nodes.get(node as usize)? {
                    Node::Leaf(kind @ 1..=10) => return Some(*kind),
                    Node::Hint { node: inner, .. } => node = *inner,
                    Node::Record(_, _, Form::Positional, members) if members.len() == 1 => {
                        node = members[0].node;
                    }
                    _ => return None,
                }
            }
            None
        }

        /// Refuses incomparable extents, invalid bounds and defaults outside their extents.
        pub fn check_command_extents(&self) -> Result<(), String> {
            for tool in self.tools.iter().filter(|t| t.role == Role::Commands) {
                let mut seen = vec![false; self.nodes.len()];
                let mut pending = vec![(tool.node, tool.path.clone())];
                while let Some((at, path)) = pending.pop() {
                    let Some(visited) = seen.get_mut(at as usize) else {
                        return Err("export a valid command description".into());
                    };
                    if *visited {
                        continue;
                    }
                    *visited = true;
                    match &self.nodes[at as usize] {
                        Node::Hint { node, extent, .. } => {
                            if let Some([lo, hi]) = extent {
                                if !lo.is_finite()
                                    || !hi.is_finite()
                                    || lo > hi
                                    || self.numeric_kind(*node).is_none()
                                {
                                    return Err(format!("{}: an extent needs a number or transparent numeric wrapper and finite ordered bounds; change the field or remove its extent", tool.path));
                                }
                            }
                            pending.push((*node, path));
                        }
                        Node::Record(_, _, _, members) | Node::Enum(_, _, members) => {
                            for m in members {
                                let field = format!("{path}.{}", m.name);
                                if m.defaulted {
                                    self.check_command_value(m.node, &m.default)
                                        .map_err(|e| format!("{field} default: {e}"))?;
                                }
                                pending.push((m.node, field));
                            }
                        }
                        Node::Seq { item, .. } | Node::Array { item, .. } | Node::Option(item) => {
                            pending.push((*item, path))
                        }
                        _ => {}
                    }
                }
            }
            Ok(())
        }

        /// Lists a game's one command enum; absent in a delivery. Refuses a second declaration.
        #[exact_game_derive::development_only]
        pub fn commands<T: data::DevelopmentCommands>(&mut self) {
            assert!(
                !self.tools.iter().any(|t| t.role == Role::Commands),
                "declare one development command enum"
            );
            let node = self.node(&T::shape(), T::about());
            self.tools.push(Tool {
                role: Role::Commands,
                node,
                path: T::NAME.into(),
            });
        }

        /// Adds a game's `assets!` declarations (its `ASSETS`), after any added
        /// before: the bake checks them against the files.
        pub fn declare(&mut self, declared: &[super::Declared]) {
            for d in declared {
                self.assets.push(Asset {
                    name: d.name.into(),
                    kind: d.kind,
                    code: d.code,
                    path: d.path.into(),
                    facts: d.facts.iter().map(|f| String::from(*f)).collect(),
                    file: d.file.into(),
                    line: d.line,
                });
            }
        }

        /// The hash of the description's canonical encoding: what "the schema is
        /// stale" compares. A field renamed, a unit added or a capacity changed moves
        /// it, and no wire schema.
        pub fn digest(&self) -> u64 {
            let mut h = Hasher::new();
            h.bytes(&data::encode(self));
            h.finish()
        }

        /// The bytes a tool reads: the description's encoding, then its digest.
        pub fn export(&self) -> Vec<u8> {
            let mut bytes = data::encode(self);
            bytes.extend(self.digest().to_le_bytes());
            bytes
        }

        /// [`describe`](super::describe) with its list unchecked, for the check that
        /// must refuse it.
        #[cfg(debug_assertions)]
        #[doc(hidden)]
        pub fn unchecked<G: Game, A: Authored>() -> Result<Description, String> {
            describe::<G, A>(false)
        }

        /// A digest that leaves out every field's and variant's name and each
        /// listed type's path, for the check that a rename moves the digest to
        /// refuse.
        #[cfg(debug_assertions)]
        #[doc(hidden)]
        pub fn digest_without_names(&self) -> u64 {
            let mut d = self.clone();
            d.tools.iter_mut().for_each(|t| t.path.clear());
            for node in &mut d.nodes {
                if let Node::Record(.., members) | Node::Enum(.., members) = node {
                    members.iter_mut().for_each(|m| m.name.clear());
                }
            }
            d.digest()
        }

        fn column(&mut self, list: u32, id: u64, names: [&str; 2], sort: Sort, node: Option<u32>) {
            let [name, short] = names.map(String::from);
            self.columns.push(Column {
                id,
                list,
                name,
                short,
                sort,
                node,
            });
        }

        /// The node of a shape with its notes, once by its value.
        fn node(&mut self, shape: &Shape, about: About) -> u32 {
            if let About::Hint(
                about,
                data::Hint {
                    extent,
                    step,
                    group,
                    kind,
                },
            ) = about
            {
                let node = self.node(shape, about());
                return self.push(Node::Hint {
                    node,
                    extent,
                    step,
                    group: group.into(),
                    kind: kind.into(),
                });
            }
            let (cap, items) = match about {
                About::Capped(n, items) => (Some(n), items),
                About::Items(items) => (None, items),
                _ => (None, About::plain as fn() -> About),
            };
            let node = match shape {
                Shape::Str(_) => Node::Str(cap),
                Shape::Seq(item, _) => Node::Seq {
                    item: self.node(item, items()),
                    cap,
                },
                Shape::Array(item, n) => Node::Array {
                    item: self.node(item, items()),
                    n: *n,
                },
                Shape::Option(item) => Node::Option(self.node(item, items())),
                Shape::Record(r) => {
                    let (short, told) = match about {
                        About::Record(short, told) => (short, told),
                        _ => (r.name, NONE),
                    };
                    let fields = self.members(&r.fields, told);
                    Node::Record(
                        r.id,
                        vec![short.into(), r.name.into()],
                        told.form.into(),
                        fields,
                    )
                }
                Shape::Enum(e) => {
                    let (short, alts) = match about {
                        About::Enum(short, alts) => (short, alts),
                        _ => (e.name, &[][..]),
                    };
                    let mut variants = Vec::new();
                    for (i, v) in e.variants.iter().enumerate() {
                        let told = alts.get(i).copied().unwrap_or(NONE);
                        let (fields, names) =
                            (self.members(&v.fields, told), vec![v.name.into(); 2]);
                        let id = data::variant_id(e.id, v.tag);
                        let node = self.push(Node::Record(id, names, told.form.into(), fields));
                        let (tag, name) = (v.tag, v.name.into());
                        variants.push(Member {
                            tag,
                            name,
                            node,
                            ..Member::default()
                        });
                    }
                    Node::Enum(e.id, vec![short.into(), e.name.into()], variants)
                }
                leaf => {
                    let mut w = Writer::new();
                    leaf.encode(&mut w);
                    Node::Leaf(w.as_bytes()[0])
                }
            };
            self.push(node)
        }

        fn push(&mut self, node: Node) -> u32 {
            let found = self.nodes.iter().position(|n| *n == node);
            found.unwrap_or_else(|| {
                self.nodes.push(node);
                self.nodes.len() - 1
            }) as u32
        }

        fn members(&mut self, fields: &[Field], told: Fields) -> Vec<Member> {
            let mut out = Vec::new();
            for (i, f) in fields.iter().enumerate() {
                let t = told.fields.get(i);
                let mut default = Writer::new();
                let encoder = t.and_then(|t| t.default);
                encoder.inspect(|encode| encode(&mut default));
                let about = t.map_or(About::Plain, |t| (t.about)());
                let (tag, name, node) = (f.tag, f.name.into(), self.node(&f.shape, about));
                let (defaulted, default) = (encoder.is_some(), default.into_bytes());
                let unit = t.map_or("", |t| t.unit).into();
                out.push(Member {
                    tag,
                    name,
                    node,
                    defaulted,
                    default,
                    unit,
                });
            }
            out
        }
    }
}
