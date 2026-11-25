//! The world's hash, and a durable save (LLP 1183 D5; LLP 1183.000 F6;
//! LLP 1183.003 T2).
//!
//! A save is a header that names its schema (the identity, the tick rate, the id of
//! the chance mix, and every component, field and variant by id and tag), then the
//! saved state packed with no tag on any row. A release reads it without names.
//! Neither the hash nor a save depends on the rows a page holds: a save written at
//! one page size loads at the other.
//! No landed save used `CONTENT` before this layout: clip libraries were `PACKED`,
//! which a content registration refuses by name.

use crate::chance::CHANCE_ID;
use crate::data::{Data, DecodeError, Hasher, Reader, Shape, Wire, Writer};
use crate::data::{LoadReport, Migration};
use crate::hier::LinkRule;
use crate::input::Pending;
use crate::outbox::{Cue, Message};
use crate::registry::{Registration, Schema, SimError};
use crate::sim::{Calls, Game, Identity, Sim};
use crate::world::World;
use exact_game_store::{At, Component, Entity, Fault, Store};
use std::fmt;
use std::panic::Location;
use std::rc::Rc;

const MAGIC: &[u8; 8] = b"EXACT3GS";
/// The format's version. It names the hash too: a save holds the digest of what
/// was emitted, which continues under the hash that made it and no other.
const VERSION: u32 = 5;
/// How a column or a resource is stored in a save: every present row, packed in
/// entity order. It is the one form there is.
const PACKED: u8 = 0;
/// A content resource: its digest is in the entry and its value section is empty.
const CONTENT: u8 = 1;

/// Why a save was refused.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(not(all(target_arch = "wasm32", not(debug_assertions))), derive(Debug))]
pub enum LoadError {
    /// A content initialiser or a pending content edit was refused.
    Content(crate::data::refusal::Fragment),
    #[doc = "The bytes are not a save of this engine."]
    NotASave,
    #[doc = "The save's format version is not the one this build reads."]
    Version { saved: u32 },
    #[doc = "The save was made under another chance mix."]
    Chance { saved: u64, current: u64 },
    #[doc = "The save holds a component this game does not register."]
    UnknownComponent { id: u64 },
    #[doc = "The save holds a resource this game does not register."]
    UnknownResource { id: u64 },
    #[doc = "The header names one resource more than once."]
    DuplicateResource { id: u64 },
    #[doc = "A content resource has bytes in its value section."]
    ContentSection { id: u64 },
    #[doc = "The save holds state of a capability this game does not register."]
    UnknownCapability { name: String },
    #[doc = "A column or resource is stored in a form this build does not read."]
    UnknownStorage { id: u64, storage: u8 },
    #[doc = "A resource changed between ordinary saved state and immutable content."]
    ResourceClass {
        id: u64,
        name: &'static str,
        saved_content: bool,
    },
    #[doc = "The save was made at another tick rate."]
    Mismatch {
        what: &'static str,
        saved: u32,
        current: u32,
    },
    #[doc = "A content resource differs from the one that wrote the save."]
    ContentMismatch {
        id: u64,
        name: &'static str,
        saved: u64,
        current: u64,
    },
    #[doc = "The game's registration is refused."]
    Registration(SimError),
    #[doc = "A section does not decode."]
    Decode(DecodeError),
    #[doc = "A relation row breaks a rule of the parent relation at this entity."]
    Links { entity: Entity, rule: LinkRule },
}

impl From<DecodeError> for LoadError {
    fn from(error: DecodeError) -> LoadError {
        LoadError::Decode(error)
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Content(e) => crate::content::display(e, f),
            Self::NotASave => f.write_str("the bytes are not a save of this engine"),
            Self::Version { saved } => write!(f, "the save's format is version {saved}; this build reads {VERSION}"),
            Self::Chance { saved, current } => write!(f, "the save was made under chance mix {saved:#018x}; this build's is {current:#018x}"),
            Self::UnknownComponent { id } => write!(f, "the save holds component {id:#018x}, which this game does not register; register its list, or migrate the save"),
            Self::UnknownResource { id } => write!(f, "the save holds resource {id:#018x}, which this game does not register"),
            Self::DuplicateResource { id } => write!(f, "the save's header names resource {id:#018x} twice; write each resource once"),
            Self::ContentSection { id } => write!(f, "the content resource {id:#018x} has a non-empty value section; write its digest in the header and leave its section empty"),
            Self::UnknownCapability { name } => write!(f, "the save holds state of the capability `{name}`, which this game does not register"),
            Self::UnknownStorage { id, storage } => write!(f, "{id:#018x} is stored in form {storage}, which this build does not read"),
            Self::ResourceClass { id: _, name, saved_content } => {
                let (saved, current) = if *saved_content { ("content", "an ordinary resource") } else { ("an ordinary resource", "content") };
                write!(f, "the resource `{name}` is {saved} in the save and {current} in this build; register it as content in both builds, or migrate the save")
            }
            Self::Mismatch { what, saved, current } => write!(f, "the save's {what} is {saved}; the game registers {current}"),
            Self::ContentMismatch { id: _, name, saved, current } => write!(f, "the content `{name}` has digest {current:#018x}, but the save names {saved:#018x}; use the content that wrote the save, or start a new game"),
            Self::Registration(error) => error.fmt(f),
            Self::Decode(error) => error.fmt(f),
            Self::Links { entity, rule } => write!(f, "the save's parent relation is broken at {entity}: {rule}; a save this engine wrote holds no such row"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Metadata read by the same reader that loads a save; no world is constructed.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveHeader {
    pub identity: Identity,
    /// Content resources as `(id, digest)`, in id order.
    pub content: Vec<(u64, u64)>,
    pub description: crate::Description,
    pub tick: crate::Tick,
    pub seed: u64,
    pub arguments: Vec<u8>,
}

/// One column or resource of a save's header.
pub(crate) struct Entry {
    pub id: u64,
    pub shape: Option<Shape>,
    pub digest: Option<u64>,
}

impl Entry {
    pub(crate) fn shape(&self) -> &Shape {
        self.shape.as_ref().expect("a packed entry has a shape")
    }
}

/// A save taken apart: its header, and each section's bytes.
pub(crate) struct Parsed<'a> {
    pub version: u32,
    pub identity: Identity,
    pub hz: u32,
    pub args_shape: Shape,
    pub columns: Vec<Entry>,
    pub resources: Vec<Entry>,
    pub tick: u64,
    pub seed: u64,
    pub args: &'a [u8],
    pub content_args: &'a [u8],
    pub allocator: &'a [u8],
    pub column_rows: Vec<&'a [u8]>,
    pub resource_values: Vec<&'a [u8]>,
    pub input: &'a [u8],
    pub messages: &'a [u8],
    pub cues: &'a [u8],
    pub digest: u64,
    pub capabilities: Vec<(&'a str, &'a [u8])>,
}

impl<'a> Parsed<'a> {
    #[inline(never)]
    fn read_entries(r: &mut Reader<'a>, content: bool) -> Result<Vec<Entry>, LoadError> {
        let at = r.position();
        let count = r.count()?;
        if count > r.rest().len() / 9 {
            return Err(DecodeError::Invalid {
                at,
                what: "a count whose entries fit in the remaining bytes",
            }
            .into());
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let (id, storage) = (r.u64()?, r.u8()?);
            let (shape, digest) = match storage {
                PACKED => (Some(Shape::decode(r)?), None),
                CONTENT if content => (None, Some(r.u64()?)),
                _ => return Err(LoadError::UnknownStorage { id, storage }),
            };
            if content && entries.iter().any(|entry: &Entry| entry.id == id) {
                return Err(LoadError::DuplicateResource { id });
            }
            entries.push(Entry { id, shape, digest });
        }
        Ok(entries)
    }

    #[inline(never)]
    fn read_sections(r: &mut Reader<'a>, n: usize) -> Result<Vec<&'a [u8]>, LoadError> {
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(r.bytes()?);
        }
        Ok(out)
    }

    /// What every save begins with: its version and the identity of the game that
    /// wrote it; refuses bytes that are not a save of a version this build reads.
    fn head(r: &mut Reader<'a>) -> Result<(u32, Identity), LoadError> {
        if r.take(MAGIC.len()).ok() != Some(MAGIC) {
            return Err(LoadError::NotASave);
        }
        let saved = r.u32()?;
        if !(3..=VERSION).contains(&saved) {
            return Err(LoadError::Version { saved });
        }
        Ok((saved, Identity::decode(r)?))
    }

    #[inline(never)]
    pub fn read(bytes: &'a [u8]) -> Result<Parsed<'a>, LoadError> {
        let r = &mut Reader::new(bytes);
        let (saved, identity) = Self::head(r)?;
        let (hz, chance) = (r.u32()?, r.u64()?);
        if chance != CHANCE_ID {
            return Err(LoadError::Chance {
                saved: chance,
                current: CHANCE_ID,
            });
        }
        let args_shape = Shape::decode(r)?;
        let columns = Self::read_entries(r, false)?;
        let resources = Self::read_entries(r, true)?;
        let (tick, seed, args) = (r.u64()?, r.u64()?, r.bytes()?);
        let content_args = if resources.iter().any(|entry| entry.digest.is_some()) {
            r.bytes()?
        } else {
            args
        };
        let allocator = r.bytes()?;
        let column_rows = Self::read_sections(r, columns.len())?;
        let resource_values = Self::read_sections(r, resources.len())?;
        if let Some((entry, _)) = resources
            .iter()
            .zip(&resource_values)
            .find(|(entry, value)| entry.digest.is_some() && !value.is_empty())
        {
            return Err(LoadError::ContentSection { id: entry.id });
        }
        let (input, messages, cues, digest) = (r.bytes()?, r.bytes()?, r.bytes()?, r.u64()?);
        let mut capabilities = Vec::new();
        for _ in 0..r.count()? {
            capabilities.push((r.str()?, r.bytes()?));
        }
        r.finish()?;
        Ok(Parsed {
            version: saved,
            identity,
            hz,
            args_shape,
            columns,
            resources,
            tick,
            seed,
            args,
            content_args,
            allocator,
            column_rows,
            resource_values,
            input,
            messages,
            cues,
            digest,
            capabilities,
        })
    }
}

fn digest(scratch: &mut Writer, write: impl FnOnce(&mut Writer)) -> u64 {
    scratch.clear();
    write(scratch);
    let mut hash = Hasher::new();
    hash.bytes(scratch.as_bytes());
    hash.finish()
}

impl Sim {
    /// The identity of the game that wrote a save, read as `load` reads it and
    /// nothing past it, so a host refuses another game's save before a world is
    /// made. Refuses bytes that are not a save of a version this build reads.
    #[inline]
    pub fn identity_of(bytes: &[u8]) -> Result<Identity, LoadError> {
        Ok(Parsed::head(&mut Reader::new(bytes))?.1)
    }

    /// Reads a save's metadata, refusing malformed sections through the save reader.
    pub fn inspect(bytes: &[u8]) -> Result<SaveHeader, LoadError> {
        let p = Parsed::read(bytes)?;
        Ok(SaveHeader {
            identity: p.identity,
            content: p
                .resources
                .iter()
                .filter_map(|e| e.digest.map(|digest| (e.id, digest)))
                .collect(),
            tick: crate::Tick(p.tick),
            seed: p.seed,
            arguments: p.args.to_vec(),
            description: crate::Description {
                arguments: p.args_shape,
                columns: p
                    .columns
                    .into_iter()
                    .map(|e| (e.id, e.shape.expect("a column is packed")))
                    .collect(),
                resources: p
                    .resources
                    .iter()
                    .filter_map(|e| e.shape.clone().map(|shape| (e.id, shape)))
                    .collect(),
                content: p
                    .resources
                    .iter()
                    .filter_map(|e| e.digest.map(|_| e.id))
                    .collect(),
                input_shapes: crate::InputEvent::shape(),
                chance: CHANCE_ID,
                tick_rate: p.hz,
            },
        })
    }

    /// The pending input as a save holds it.
    fn pending(&self) -> Pending {
        let mut input = self.input.clone();
        if self.world.store.work().fault(Fault::SaveDropsInput) {
            input.forget();
        }
        input.pending
    }

    fn digest(&self, cached: bool, at: At) -> u64 {
        self.whole();
        let (w, schema, scratch) = (&self.world, &self.world.schema, &mut Writer::new());
        let mut hash = Hasher::new();
        for word in [w.tick, schema.registration.hz as u64, w.seed, CHANCE_ID] {
            hash.u64(word);
        }
        scratch.clear();
        (self.calls.encode_args)(&*self.args, scratch);
        hash.bytes(scratch.as_bytes());
        hash.u64(w.store.allocator_root(scratch, cached, at));
        for slot in &schema.resources_by_id {
            hash.u64(schema.resources[*slot].id);
            hash.u64(w.resources.hash(*slot, scratch, cached, &w.store));
        }
        let outbox = w.outbox.borrow();
        hash.u64(digest(scratch, |s| self.pending().hash_encode(s)));
        self.input.hash_moves(&mut hash, scratch);
        if w.store.work().fault(Fault::HashCoversOutbox) {
            hash.u64(digest(scratch, |s| outbox.messages.encode(s)));
            hash.u64(digest(scratch, |s| outbox.cues.encode(s)));
        }
        hash.u64(outbox.digest);
        let columns = schema.saved.iter().map(|slot| &w.store.columns()[*slot]);
        for root in columns.map(|column| column.root(scratch, cached, at)) {
            if root != 0 {
                hash.u64(root);
            }
        }
        for capability in &w.capabilities {
            let saved = digest(scratch, |s| capability.save(s));
            if !scratch.as_bytes().is_empty() {
                hash.str(capability.name());
                hash.u64(saved);
            }
        }
        hash.finish()
    }

    /// A digest of what determines the world's future, and of everything it has
    /// emitted: the tick, the rate, the seed, the chance mix, the arguments, the
    /// allocator, resources, pending input, the emitted digest, each saved column
    /// that holds a row, in id order, and each capability that saves something:
    /// its name and its saved state. A capability that saves nothing is in no hash
    /// and no save, so registering it changes neither.
    ///
    /// Derived state and looks are not in it. Neither is what was emitted and not
    /// yet handed over, which a save holds: the hash does not move when a host
    /// takes delivery. Nor is the page size: two worlds with the same rows hash
    /// alike in pages of 64 rows and of 512.
    ///
    /// It is computed when asked, never by a step, and costs the pages written
    /// since the last one: each page caches the sum of its rows' hashes. Held pointer
    /// moves additionally sort by player and view and encode once per hash; an empty
    /// held list adds no bytes or allocation.
    #[track_caller]
    pub fn hash(&self) -> u64 {
        self.digest(true, Location::caller())
    }

    /// The same digest with every page encoded again, for a check of the cache.
    #[track_caller]
    pub fn hash_uncached(&self) -> u64 {
        self.digest(false, Location::caller())
    }

    /// The world as bytes that another process, architecture or release can load.
    #[track_caller]
    pub fn save(&self) -> Vec<u8> {
        self.save_retained::<false>(&[])
    }
    #[track_caller]
    pub(crate) fn save_retained<const OMIT: bool>(
        &self,
        omit_paged: &[crate::paged::PagedOps],
    ) -> Vec<u8> {
        self.whole();
        let at = Location::caller();
        let (world, schema, w) = (&self.world, &self.world.schema, &mut Writer::new());
        let registration = &schema.registration;
        w.raw(MAGIC);
        w.u32(VERSION);
        self.identity.encode(w);
        w.u32(registration.hz);
        w.u64(CHANCE_ID);
        (self.calls.args_shape)().encode(w);
        let columns = world.store.columns();
        w.len(schema.saved.len());
        for column in schema.saved.iter().map(|slot| &columns[*slot]) {
            w.u64(column.kind().id());
            w.u8(PACKED);
            column.kind().shape().expect("a saved column").encode(w);
        }
        w.len(schema.resources.len());
        for resource in schema
            .resources_by_id
            .iter()
            .map(|slot| (*slot, schema.resources[*slot]))
        {
            w.u64(resource.1.id);
            if schema.content.contains(&resource.0) && !world.resources.bytes_in_save() {
                w.u8(CONTENT);
                let content = schema.registration.content_ops();
                w.u64((content.digest)(&world.resources, resource.0));
            } else {
                w.u8(PACKED);
                (resource.1.shape)().encode(w);
            }
        }
        w.u64(world.tick);
        w.u64(world.seed);
        w.section(|w| (self.calls.encode_args)(&*self.args, w));
        if !schema.content.is_empty() {
            w.section(|w| (self.calls.encode_args)(&*self.content_args, w));
        }
        w.section(|w| world.store.encode_allocator(w, at));
        for slot in &schema.saved {
            w.section(|w| columns[*slot].encode(w, at));
        }
        for slot in &schema.resources_by_id {
            w.section(|w| {
                if !schema.content.contains(slot) || world.resources.bytes_in_save() {
                    if OMIT
                        && omit_paged
                            .iter()
                            .any(|(id, ..)| *id == schema.resources[*slot].id)
                    {
                        w.bool(false);
                    } else {
                        world.resources.encode(*slot, w);
                    }
                }
            });
        }
        let outbox = world.outbox.borrow();
        w.section(|w| {
            self.pending().encode(w);
            if !self.input.moves.is_empty() {
                self.input.moves.encode(w);
            }
        });
        w.section(|w| outbox.messages.encode(w));
        w.section(|w| outbox.cues.encode(w));
        w.u64(outbox.digest);
        let mut saved = Vec::new();
        for capability in &world.capabilities {
            let mut bytes = Writer::new();
            capability.save(&mut bytes);
            if !bytes.as_bytes().is_empty() {
                saved.push((capability.name(), bytes));
            }
        }
        w.len(saved.len());
        for (name, bytes) in &saved {
            w.str(name);
            w.bytes(bytes.as_bytes());
        }
        std::mem::take(w).into_bytes()
    }

    /// A simulation that continues from a save, as a new history confirmed through
    /// the tick it starts at, in pages of the size the game registers. Derived
    /// state is rebuilt.
    ///
    /// A save from a schema that lacks a field marked `#[data(default)]` loads. An
    /// unknown component, an unknown storage form and another chance mix are
    /// refused by id; nothing is skipped.
    pub fn load<G: Game>(bytes: &[u8]) -> Result<Sim, LoadError> {
        Self::load_calls(bytes, Calls::of::<G>(), None, None, None)
    }

    /// As [`Sim::load`], with a behaviour broken on purpose from the start.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn load_seeded<G: Game>(bytes: &[u8], fault: Fault) -> Result<Sim, LoadError> {
        Self::load_calls(bytes, Calls::of::<G>(), Some(fault), None, None)
    }

    /// As [`Sim::load`], with a behaviour of the hierarchy broken on purpose from
    /// the start.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn load_hier_seeded<G: Game>(
        bytes: &[u8],
        fault: crate::HierFault,
    ) -> Result<Sim, LoadError> {
        Self::load_calls(bytes, Calls::of::<G>(), None, Some(fault), None)
    }

    /// Loads the save's content and pending edits from this session's source.
    /// Runs no setup and changes no starting digests.
    pub fn load_with<G: Game>(bytes: &[u8], content: &crate::Content) -> Result<Sim, LoadError> {
        Self::load_calls(bytes, Calls::of::<G>(), None, None, Some(content))
    }

    #[inline(never)]
    fn load_world(
        p: &Parsed<'_>,
        schema: &Rc<Schema>,
        _fault: Option<Fault>,
        _hier: Option<crate::HierFault>,
    ) -> Result<World, LoadError> {
        let registration = &schema.registration;
        if p.hz != registration.hz {
            return Err(LoadError::Mismatch {
                what: "tick rate",
                saved: p.hz,
                current: registration.hz,
            });
        }
        let store = Store::new(registration.page_rows, schema.kinds());
        let mut world = World::new(schema.clone(), store, p.seed);
        #[cfg(debug_assertions)]
        if let Some(f) = _fault {
            world.store.work().inject(f);
        }
        #[cfg(debug_assertions)]
        if let Some(f) = _hier {
            world.hier.inject(f);
        }
        world.tick = p.tick;
        // The allocator and every column are read and checked apart from the
        // store, and installed together once all of them are valid.
        let allocator = &mut Reader::new(p.allocator);
        let mut loaded = world.store.decode_allocator(allocator)?;
        allocator.finish()?;
        let mut relation = Vec::new();
        for (entry, rows) in p.columns.iter().zip(&p.column_rows) {
            let known = schema
                .saved
                .iter()
                .find(|slot| schema.columns[**slot].id == entry.id);
            let slot = *known.ok_or(LoadError::UnknownComponent { id: entry.id })?;
            let mut wire = Wire::default();
            let current = world.store.columns()[slot]
                .kind()
                .shape()
                .expect("a saved column");
            entry.shape().evolved(&current, entry.id, &mut wire)?;
            let r = &mut Reader::evolving(rows, &wire);
            world.store.decode_column(&mut loaded, slot, r)?;
            r.finish()?;
            if entry.id == <crate::hier::Links as Component>::ID {
                relation = crate::hier::relation(&world, &mut Reader::evolving(rows, &wire))?;
            }
        }
        world.store.restore(&loaded);
        drop(loaded);
        // Nothing walks the relation before it is checked.
        crate::hier::check(&world, &relation)
            .map_err(|(entity, rule)| LoadError::Links { entity, rule })?;
        for (entry, value) in p.resources.iter().zip(&p.resource_values) {
            let known = (0..schema.resources.len()).find(|s| schema.resources[*s].id == entry.id);
            let slot = known.ok_or(LoadError::UnknownResource { id: entry.id })?;
            if entry.digest.is_some() {
                continue;
            }
            if schema.content.contains(&slot) {
                return Err(LoadError::UnknownStorage {
                    id: entry.id,
                    storage: PACKED,
                });
            }
            let mut wire = Wire::default();
            entry
                .shape()
                .evolved(&(schema.resources[slot].shape)(), entry.id, &mut wire)?;
            let r = &mut Reader::evolving(value, &wire);
            if r.bool()? {
                let value = (schema.resources[slot].decode)(r)?;
                let revision = world.store.mark();
                world.resources.set(slot, value, revision);
            }
            r.finish()?;
        }
        {
            let outbox = world.outbox.get_mut();
            outbox.messages = Vec::<Message>::decode(&mut Reader::new(p.messages))?;
            outbox.cues = Vec::<Cue>::decode(&mut Reader::new(p.cues))?;
            outbox.digest = p.digest;
        }
        for (name, _) in &p.capabilities {
            if !world.capabilities.iter().any(|c| c.name() == *name) {
                return Err(LoadError::UnknownCapability {
                    name: (*name).to_string(),
                });
            }
        }
        // A capability the save does not name saved nothing: it loads from no bytes.
        for capability in world.capabilities.iter_mut() {
            let named = p.capabilities.iter().find(|c| c.0 == capability.name());
            capability.load(&mut Reader::new(named.map_or(&[], |c| c.1)))?;
        }
        Ok(world)
    }

    #[inline(never)]
    pub(crate) fn load_calls(
        bytes: &[u8],
        calls: Calls,
        fault: Option<Fault>,
        hier: Option<crate::HierFault>,
        source: Option<&crate::Content>,
    ) -> Result<Sim, LoadError> {
        let schema = Rc::new(Schema::new((calls.registration)()).map_err(LoadError::Registration)?);
        if let Some(hook) = &schema.registration.load_hook {
            return (hook.load)(bytes, calls, schema.clone(), fault, hier, source);
        }
        Self::load_ready(bytes, calls, schema, fault, hier, source, false)
    }
    #[allow(clippy::too_many_arguments)]
    fn load_ready(
        bytes: &[u8],
        calls: Calls,
        schema: Rc<Schema>,
        fault: Option<Fault>,
        hier: Option<crate::HierFault>,
        source: Option<&crate::Content>,
        continued: bool,
    ) -> Result<Sim, LoadError> {
        let p = Parsed::read(bytes)?;
        #[cfg(debug_assertions)]
        crate::content::observe_construction(&schema, source);
        for entry in &p.resources {
            let slot = (0..schema.resources.len())
                .find(|slot| schema.resources[*slot].id == entry.id)
                .ok_or(LoadError::UnknownResource { id: entry.id })?;
            let saved_content = entry.digest.is_some();
            let current_content = schema.content.contains(&slot);
            if saved_content != current_content {
                return Err(LoadError::ResourceClass {
                    id: entry.id,
                    name: schema.resources[slot].name,
                    saved_content,
                });
            }
        }
        let mut wire = Wire::default();
        p.args_shape.evolved(&(calls.args_shape)(), 0, &mut wire)?;
        let args = (calls.args)(p.args, &wire)?;
        let content_args = (calls.args)(p.content_args, &wire)?;
        #[cfg(debug_assertions)]
        let content_args =
            if schema.registration.content_fault == Some(crate::ContentFault::CurrentArgsOnLoad) {
                args.clone()
            } else {
                content_args
            };
        let (mut pending, moves) = Pending::read(p.input, p.version)?;
        let resources = match schema.registration.content_ops {
            Some(ops) => Some(
                (ops.load)(&schema, &*content_args, source, &p.resources, &pending)
                    .map_err(LoadError::Content)?,
            ),
            None => {
                crate::content::refuse_pending(&schema, &pending).map_err(LoadError::Content)?;
                None
            }
        };
        let world = Self::load_world(&p, &schema, fault, hier)?;
        let mut sim = Sim::over(calls, world, p.identity).map_err(LoadError::Registration)?;
        sim.args = args;
        sim.content_args = content_args;
        if let Some(install) = resources {
            install(&mut sim);
        }
        #[cfg(debug_assertions)]
        if sim
            .world
            .resources
            .fault(crate::ContentFault::RebuildOnOpen)
        {
            sim.world.resources.count(|w| w.setups += 1);
            (calls.setup)(&mut sim.world, &*sim.content_args);
        }
        for slot in &schema.content {
            let entry = p
                .resources
                .iter()
                .find(|e| e.id == schema.resources[*slot].id)
                .ok_or(LoadError::UnknownResource {
                    id: schema.resources[*slot].id,
                })?;
            let saved = entry.digest.ok_or(LoadError::UnknownStorage {
                id: entry.id,
                storage: PACKED,
            })?;
            let content = schema.registration.content_ops();
            let current = (content.digest)(&sim.world.resources, *slot);
            #[cfg(debug_assertions)]
            let skip = sim
                .world
                .resources
                .fault(crate::registry::ContentFault::SkipDigest);
            #[cfg(not(debug_assertions))]
            let skip = false;
            let continued_computed = continued
                && schema
                    .registration
                    .initialisers
                    .iter()
                    .any(|i| i.id == entry.id && !i.supplied);
            if saved != current && !skip && !continued_computed {
                return Err(LoadError::ContentMismatch {
                    id: entry.id,
                    name: schema.resources[*slot].name,
                    saved,
                    current,
                });
            }
        }
        // A queued change of arguments was encoded under the save's schema too: it
        // is read under that schema, and kept as this build encodes it.
        let keep = sim.world.store.work().fault(Fault::KeepQueuedArguments);
        for queued in pending.arguments() {
            let args = sim.decode_args(queued, &wire)?;
            if !keep {
                let mut w = Writer::new();
                (calls.encode_args)(&*args, &mut w);
                *queued = w.into_bytes();
            }
            sim.queued
                .push_back((crate::Tick(0), args.clone(), sim.pause_value(&*args)));
        }
        for (args, tick) in sim.queued.iter_mut().zip(pending.argument_ticks()) {
            args.0 = tick;
        }
        sim.input.pending = pending;
        sim.input.moves = moves;
        sim.args_paused = sim.pause_value(&*sim.args);
        sim.refresh_pause();
        sim.rebuild_derived();
        let at = sim.world.store.revision();
        sim.epochs.start_over(at, &sim.world.hier);
        Ok(sim)
    }
}

type PrepareLoad = fn(
    &[u8],
    Calls,
    Rc<Schema>,
    Option<Fault>,
    Option<crate::HierFault>,
    Option<&crate::Content>,
) -> Result<Sim, LoadError>;
#[allow(clippy::too_many_arguments)]
fn migrated_load(
    bytes: &[u8],
    calls: Calls,
    schema: Rc<Schema>,
    fault: Option<Fault>,
    hier: Option<crate::HierFault>,
    source: Option<&crate::Content>,
    report: Option<(Prepare, &mut LoadReport)>,
) -> Result<Sim, LoadError> {
    let identity = Sim::identity_of(bytes)?;
    let definition = schema
        .registration
        .load_hook
        .as_ref()
        .map(|m| m.definition());
    let steps = definition.and_then(|m| m.paths.iter().find(|p| p.0 == identity));
    let mut unreported = LoadReport::default();
    let migrated = if steps.is_some() || report.is_some() {
        let (run, report) = report.unwrap_or((prepare::<false>, &mut unreported));
        Some(run(
            bytes,
            &schema,
            (calls.args_shape)(),
            steps.map_or(&[], |p| &p.1),
            report,
            definition.map_or(0, |m| m.fault),
        )?)
    } else {
        None
    };
    let continued = steps.is_some();
    Sim::load_ready(
        migrated.as_deref().unwrap_or(bytes),
        calls,
        schema,
        fault,
        hier,
        source,
        continued,
    )
}
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $(pub(crate) fn $name($($arg: $ty),*) -> crate::data::refusal::Fragment {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { crate::data::refusal::Fragment::new(format!($message), $code, vec![$($arg.into()),*]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { crate::data::refusal::Fragment::delivery($code, vec![$($arg.into()),*]) }
        })*
    };
}
refusals! {
    invalid_continuation(old_logic: u64, old_content: u64, current_logic: u64, current_content: u64, expected_logic: u64, expected_content: u64) = "E0138": "identity ({old_logic:#018x}, {old_content:#018x}) continues into ({current_logic:#018x}, {current_content:#018x}), conflicting with ({expected_logic:#018x}, {expected_content:#018x}); list each earlier identity once, directly under the build identity, with every step needed to reach it";
}
type Prepare =
    fn(&[u8], &Schema, Shape, &[Migration], &mut LoadReport, u8) -> Result<Vec<u8>, LoadError>;
#[derive(Clone)]
pub(crate) struct Migrations {
    current: Identity,
    paths: Vec<(Identity, Vec<Migration>)>,
    fault: u8,
    invalid: Option<(Identity, Identity)>,
}
#[derive(Clone)]
pub(crate) struct LoadHook {
    pub(crate) definition: Rc<dyn std::any::Any>,
    pub(crate) check: fn(&dyn std::any::Any) -> Result<(), SimError>,
    load: PrepareLoad,
    accepts: fn(&Sim, Identity, Identity) -> bool,
}
impl LoadHook {
    fn definition(&self) -> &Migrations {
        self.definition
            .downcast_ref()
            .expect("migration definition")
    }
}
impl Registration {
    /// Continues `old` directly into `current`. Each old identity is listed once;
    /// steps run in declaration order even when the saved shape already evolves.
    /// Lists never chain: if A to B changes a unit and B to C changes it again,
    /// the list for A must contain both steps with C as its destination.
    /// Registration refuses duplicate sources, self-continuations, and lists
    /// targeting different identities, including a destination listed as a source.
    pub fn continues(mut self, current: Identity, old: Identity, steps: Vec<Migration>) -> Self {
        let mut migrations = self
            .load_hook
            .as_ref()
            .map(|m| m.definition().clone())
            .unwrap_or(Migrations {
                current,
                paths: Vec::new(),
                fault: 0,
                invalid: None,
            });
        if !(current == migrations.current
            && old != current
            && !migrations.paths.iter().any(|p| p.0 == old))
            && migrations.invalid.is_none()
        {
            migrations.invalid = Some((old, current));
        }
        migrations.paths.push((old, steps));
        self.load_hook = Some(LoadHook {
            definition: Rc::new(migrations),
            check: |value| {
                let m: &Migrations = value.downcast_ref().expect("migration definition");
                match m.invalid {
                    Some((old, current)) => Err(SimError::InitialContent(invalid_continuation(
                        old.logic,
                        old.content,
                        current.logic,
                        current.content,
                        m.current.logic,
                        m.current.content,
                    ))),
                    None => Ok(()),
                }
            },
            load: |bytes, calls, schema, fault, hier, source| {
                migrated_load(bytes, calls, schema, fault, hier, source, None)
            },
            accepts: |sim, saved, current| {
                sim.world
                    .schema
                    .registration
                    .accepts_identity(saved, current)
            },
        });
        self
    }
    /// Whether a host may load this save under its build identity.
    pub fn accepts_identity(&self, saved: Identity, current: Identity) -> bool {
        saved == current
            || self.load_hook.as_ref().is_some_and(|m| {
                let m = m.definition();
                m.invalid.is_none() && current == m.current && m.paths.iter().any(|p| p.0 == saved)
            })
    }
    /// The earlier identities this build accepts, for a host or a kept-save check.
    pub fn continued_identities(&self) -> impl Iterator<Item = Identity> + '_ {
        self.load_hook
            .iter()
            .flat_map(|m| &m.definition().paths)
            .map(|p| p.0)
    }
    /// The build identity a listed save must carry after loading and resaving.
    /// Returns none when this registration has no direct route for `saved`.
    pub fn continuation_target(&self, saved: Identity) -> Option<Identity> {
        self.load_hook
            .as_ref()
            .map(|m| m.definition())
            .filter(|m| m.invalid.is_none() && m.paths.iter().any(|p| p.0 == saved))
            .map(|m| m.current)
    }
    /// Breaks migration preparation for its acceptance check.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn migration_seeded(mut self, fault: crate::data::MigrationFault) -> Self {
        let mut m = self
            .load_hook
            .as_ref()
            .expect("register a continuation")
            .definition()
            .clone();
        m.fault = fault as u8 + 1;
        self.load_hook.as_mut().unwrap().definition = Rc::new(m);
        self
    }
}
impl Sim {
    /// The host's identity check, present only when a continuation is registered.
    pub fn identity_acceptance(&self) -> Option<fn(&Sim, Identity, Identity) -> bool> {
        self.world
            .schema
            .registration
            .load_hook
            .as_ref()
            .map(|h| h.accepts)
    }
    /// Whether the current world lists the saved identity under this build.
    pub fn accepts_identity(&self, saved: Identity, current: Identity) -> bool {
        self.world
            .schema
            .registration
            .accepts_identity(saved, current)
    }
    /// Counts ordinary migration row work without collecting field changes.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn load_migration_work<G: Game>(bytes: &[u8]) -> Result<(Sim, LoadReport), LoadError> {
        let mut work = LoadReport::default();
        let calls = Calls::of::<G>();
        let schema = Rc::new(Schema::new((calls.registration)()).map_err(LoadError::Registration)?);
        migrated_load(
            bytes,
            calls,
            schema,
            None,
            None,
            None,
            Some((prepare::<false>, &mut work)),
        )
        .map(|sim| (sim, work))
    }
    /// Loads and reports changed, defaulted and removed records and field tags.
    pub fn load_reported<G: Game>(bytes: &[u8]) -> Result<(Sim, LoadReport), LoadError> {
        Self::load_reported_with::<G>(bytes, None)
    }
    /// A reported load with the source for any supplied content the save names.
    pub fn load_reported_with<G: Game>(
        bytes: &[u8],
        source: Option<&crate::Content>,
    ) -> Result<(Sim, LoadReport), LoadError> {
        let mut report = LoadReport::default();
        let calls = Calls::of::<G>();
        let schema = Rc::new(Schema::new((calls.registration)()).map_err(LoadError::Registration)?);
        migrated_load(
            bytes,
            calls,
            schema,
            None,
            None,
            source,
            Some((prepare::<true>, &mut report)),
        )
        .map(|sim| (sim, report))
    }
}
struct Plan<'a> {
    id: u64,
    old: &'a Shape,
    now: Shape,
    steps: Vec<(&'a Migration, Wire)>,
    removed: bool,
    convert: Option<Shape>,
}
impl<'a> Plan<'a> {
    fn new(id: u64, old: &'a Shape, steps: &'a [Migration]) -> Result<Self, LoadError> {
        let mut p = Self {
            id,
            old,
            now: old.clone(),
            steps: Vec::new(),
            removed: false,
            convert: None,
        };
        for step in steps {
            if step.source() != p.id {
                continue;
            }
            let mut wire = Wire::default();
            if let Some((shape, _)) = step.shapes() {
                p.now.evolved(shape, p.id, &mut wire)?;
            }
            p.steps.push((step, wire));
            let Some(id) = step.destination() else {
                p.removed = true;
                break;
            };
            p.id = id;
            if let Some((_, shape)) = step.shapes() {
                p.now = shape.clone();
            }
            match &mut p.now {
                Shape::Record(r) => r.id = id,
                Shape::Enum(e) => e.id = id,
                _ => {}
            }
        }
        Ok(p)
    }
    fn finish<const REPORT: bool>(&mut self, now: Shape) -> Result<(), DecodeError> {
        self.now.evolved(&now, self.id, &mut Wire::default())?;
        if REPORT {
            self.convert = Some(std::mem::replace(&mut self.now, now));
        }
        Ok(())
    }
    fn row<const REPORT: bool>(
        &self,
        r: &mut Reader,
        out: &mut Writer,
        report: &mut LoadReport,
    ) -> Result<bool, DecodeError> {
        let before = r.rest();
        self.old.skip(r)?;
        let before = &before[..before.len() - r.rest().len()];
        let mut value = Some(before.to_vec());
        for (step, wire) in &self.steps {
            let Some(bytes) = value else {
                break;
            };
            let (mut r, mut w) = (Reader::evolving(&bytes, wire), Writer::new());
            let kept = step.rewrite(&mut r, &mut w)?;
            r.finish()?;
            value = kept.then(|| w.into_bytes());
        }
        if REPORT {
            if let (Some(bytes), Some(shape)) = (&value, &self.convert) {
                let mut w = Writer::new();
                shape.convert(
                    &self.now,
                    &mut Reader::new(bytes),
                    &[],
                    &mut crate::data::Bytes::Write(&mut w),
                    &mut Vec::new(),
                )?;
                value = Some(w.into_bytes());
            }
            self.changes(report, before, value.as_deref())?;
        }
        #[cfg(debug_assertions)]
        if !REPORT {
            report.record(
                crate::data::record_id(self.old),
                !self.steps.is_empty(),
                false,
                value.is_none(),
            );
        }
        out.raw(value.as_deref().unwrap_or_default());
        Ok(value.is_some())
    }
    fn changes(
        &self,
        report: &mut LoadReport,
        before: &[u8],
        after: Option<&[u8]>,
    ) -> Result<(), DecodeError> {
        let (old, now) = (self.old, &self.now);
        let id = crate::data::record_id(old);
        let migrated = !self.steps.is_empty();
        let removed = after.is_none();
        let changed = !removed
            && (before != after.unwrap() || old.evolved(now, id, &mut Wire::default()).is_err());
        let at = report.record(id, migrated, changed, removed);
        if let (Shape::Record(a), Shape::Record(b)) = (old, now) {
            let left = LoadReport::field_bytes(a, before)?;
            let right = after
                .map(|bytes| LoadReport::field_bytes(b, bytes))
                .transpose()?;
            for (i, f) in a.fields.iter().enumerate() {
                let other = b.fields.iter().position(|n| n.tag == f.tag);
                let gone = removed || other.is_none();
                let changed = !gone
                    && (f
                        .shape
                        .evolved(&b.fields[other.unwrap()].shape, id, &mut Wire::default())
                        .is_err()
                        || left[i] != right.as_ref().unwrap()[other.unwrap()]);
                report.field(id, f.tag, changed, false, gone);
            }
            if !removed {
                let supplied = match self.convert.as_ref().unwrap_or(now) {
                    Shape::Record(record) => record,
                    _ => b,
                };
                report.records[at].defaulted += u64::from(report.defaults(id, a, supplied, b));
            }
        }
        Ok(())
    }
}

fn prepare<const REPORT: bool>(
    bytes: &[u8],
    schema: &Schema,
    args_shape: Shape,
    steps: &[Migration],
    report: &mut LoadReport,
    fault: u8,
) -> Result<Vec<u8>, LoadError> {
    let fault = if cfg!(debug_assertions) { fault } else { 0 };
    let steps = if !REPORT && fault == 10 {
        &[][..]
    } else {
        steps
    };
    let p = Parsed::read(bytes)?;
    let store = Store::new(64, vec![]);
    let allocator = store.decode_allocator(&mut Reader::new(p.allocator))?;
    let mut args = Plan::new(crate::data::record_id(&p.args_shape), &p.args_shape, steps)?;
    args.finish::<REPORT>(args_shape)?;
    let mut argument = |bytes: &[u8]| -> Result<Vec<u8>, LoadError> {
        let (mut r, mut w) = (Reader::new(bytes), Writer::new());
        if !args.row::<REPORT>(&mut r, &mut w, report)? {
            return Err(DecodeError::Reshaped { ty: args.id }.into());
        }
        r.finish()?;
        Ok(w.into_bytes())
    };
    let arguments = argument(p.args)?;
    let sealed = if !p.resources.iter().any(|r| r.digest.is_some()) {
        arguments.clone()
    } else if fault == 6 {
        p.content_args.to_vec()
    } else {
        argument(p.content_args)?
    };
    let (mut pending, moves) = Pending::read(p.input, p.version)?;
    for bytes in pending.arguments() {
        if fault != 7 {
            *bytes = argument(bytes)?;
        }
    }
    let mut columns = Vec::new();
    let mut resources = Vec::new();
    for (entries, values, to, column) in [
        (&p.columns, &p.column_rows, &mut columns, true),
        (&p.resources, &p.resource_values, &mut resources, false),
    ] {
        for (entry, bytes) in entries.iter().zip(values) {
            let Some(shape) = &entry.shape else {
                let mut id = Some(entry.id);
                for step in steps {
                    if id == Some(step.source()) && !step.is_typed() {
                        id = step.destination();
                    }
                }
                if let Some(id) = id {
                    to.push((id, None, entry.digest, bytes.to_vec()));
                }
                continue;
            };
            let mut plan = Plan::new(entry.id, shape, steps)?;
            if fault == 8 && plan.removed {
                plan.removed = false;
                plan.steps.clear();
            }
            if fault == 9 && plan.id != entry.id {
                plan.id = entry.id;
                plan.now = shape.clone();
            }
            let selected = !plan.steps.is_empty();
            if !REPORT && fault != 1 && plan.steps.iter().all(|(step, _)| !step.is_typed()) {
                if !plan.removed {
                    to.push((plan.id, Some(plan.now), None, bytes.to_vec()));
                }
                continue;
            }
            let target = if column {
                schema.registration.saved_column(plan.id).map(|(_, s)| s)
            } else {
                schema
                    .resources
                    .iter()
                    .find(|r| r.id == plan.id)
                    .map(|r| (r.shape)())
            };
            if !plan.removed && (REPORT || fault != 0) {
                let target = target.ok_or(if column {
                    LoadError::UnknownComponent { id: plan.id }
                } else {
                    LoadError::UnknownResource { id: plan.id }
                })?;
                let mut wire = Wire::default();
                if !selected
                    && fault != 1
                    && shape.evolved(&target, entry.id, &mut wire).is_ok()
                    && wire.is_empty()
                {
                    to.push((entry.id, Some(shape.clone()), None, bytes.to_vec()));
                    continue;
                }
                if fault == 2 {
                    shape.evolved(&target, entry.id, &mut Wire::default())?;
                }
                if fault == 3
                    && shape
                        .evolved(&target, entry.id, &mut Wire::default())
                        .is_ok()
                {
                    plan.steps.clear();
                    plan.now = shape.clone();
                }
                plan.finish::<REPORT>(target)?;
            }
            let mut value = if column {
                exact_game_store::Column::rewrite_saved(bytes, &allocator, |r, w| {
                    plan.row::<REPORT>(r, w, report)
                })?
            } else {
                let (mut r, mut w, mut value) = (Reader::new(bytes), Writer::new(), Writer::new());
                let present = r.bool()? && plan.row::<REPORT>(&mut r, &mut value, report)?;
                r.finish()?;
                w.bool(present);
                w.raw(value.as_bytes());
                w.into_bytes()
            };
            if fault == 4 && column {
                let prefix = |bytes: &[u8]| {
                    4 + u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize * 8
                };
                value = [&bytes[..prefix(bytes)], &value[prefix(&value)..]].concat();
            }
            if !plan.removed {
                to.push((plan.id, Some(plan.now), None, value));
            }
        }
    }
    let mut w = Writer::new();
    w.raw(MAGIC);
    w.u32(VERSION);
    let identity = schema
        .registration
        .load_hook
        .as_ref()
        .map(|m| m.definition())
        .filter(|m| m.paths.iter().any(|path| path.0 == p.identity))
        .map_or(p.identity, |m| m.current);
    let identity = if fault == 11 { p.identity } else { identity };
    identity.encode(&mut w);
    w.u32(p.hz);
    w.u64(CHANCE_ID);
    args.now.encode(&mut w);
    for entries in [&columns, &resources] {
        w.len(entries.len());
        for (id, shape, digest, _) in entries {
            w.u64(*id);
            if let Some(shape) = shape {
                w.u8(PACKED);
                shape.encode(&mut w);
            } else {
                w.u8(CONTENT);
                w.u64(digest.unwrap());
            }
        }
    }
    w.u64(p.tick);
    w.u64(p.seed);
    w.bytes(&arguments);
    if resources.iter().any(|r| r.2.is_some()) {
        w.bytes(&sealed);
    }
    w.bytes(p.allocator);
    for (_, _, _, bytes) in columns.iter().chain(&resources) {
        w.bytes(bytes);
    }
    w.section(|w| {
        pending.encode(w);
        if !moves.is_empty() {
            moves.encode(w);
        }
    });
    w.bytes(p.messages);
    w.bytes(p.cues);
    w.u64(p.digest);
    w.len(p.capabilities.len());
    for (name, bytes) in &p.capabilities {
        w.str(name);
        w.bytes(bytes);
    }
    Ok(w.into_bytes())
}
