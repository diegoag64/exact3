//! The world's hash, and a durable save (LLP 1183 D5; LLP 1183.000 F6;
//! LLP 1183.003 T2).
//!
//! A save is a header that names its schema (the identity, the tick rate, the id of
//! the chance mix, and every component, field and variant by id and tag), then the
//! saved state packed with no tag on any row. A release reads it without names.
//! Neither the hash nor a save depends on the rows a page holds: a save written at
//! one page size loads at the other.

use crate::chance::CHANCE_ID;
use crate::data::{Data, DecodeError, Hasher, Reader, Shape, Wire, Writer};
use crate::hier::LinkRule;
use crate::input::Pending;
use crate::outbox::{Cue, Message};
use crate::registry::{Schema, SimError};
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

/// Why a save was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The bytes are not a save of this engine.
    NotASave,
    /// The save's format version is not the one this build reads.
    Version { saved: u32 },
    /// The save was made under another chance mix.
    Chance { saved: u64, current: u64 },
    /// The save holds a component this game does not register.
    UnknownComponent { id: u64 },
    /// The save holds a resource this game does not register.
    UnknownResource { id: u64 },
    /// The save holds state of a capability this game does not register.
    UnknownCapability { name: String },
    /// A column or a resource is stored in a form this build does not read.
    UnknownStorage { id: u64, storage: u8 },
    /// The save was made at another tick rate.
    Mismatch {
        what: &'static str,
        saved: u32,
        current: u32,
    },
    /// The game's registration is refused.
    Registration(SimError),
    /// A section does not decode.
    Decode(DecodeError),
    /// A relation row breaks a rule of the parent relation at this entity.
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
            Self::NotASave => f.write_str("the bytes are not a save of this engine"),
            Self::Version { saved } => {
                write!(
                    f,
                    "the save's format is version {saved}; this build reads {VERSION}"
                )
            }
            Self::Chance { saved, current } => write!(
                f,
                "the save was made under chance mix {saved:#018x}; this build's is {current:#018x}"
            ),
            Self::UnknownComponent { id } => write!(
                f,
                "the save holds component {id:#018x}, which this game does not register; \
                 register its list, or migrate the save"
            ),
            Self::UnknownResource { id } => write!(
                f,
                "the save holds resource {id:#018x}, which this game does not register"
            ),
            Self::UnknownCapability { name } => write!(
                f,
                "the save holds state of the capability `{name}`, which this game does not register"
            ),
            Self::UnknownStorage { id, storage } => {
                write!(
                    f,
                    "{id:#018x} is stored in form {storage}, which this build does not read"
                )
            }
            Self::Mismatch {
                what,
                saved,
                current,
            } => {
                write!(
                    f,
                    "the save's {what} is {saved}; the game registers {current}"
                )
            }
            Self::Registration(error) => error.fmt(f),
            Self::Decode(error) => error.fmt(f),
            Self::Links { entity, rule } => write!(
                f,
                "the save's parent relation is broken at {entity}: {rule}; a save this engine \
                 wrote holds no such row"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// Metadata read by the same reader that loads a save; no world is constructed.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveHeader {
    pub identity: Identity,
    pub description: crate::Description,
    pub tick: crate::Tick,
    pub seed: u64,
    pub arguments: Vec<u8>,
}

/// One column or resource of a save's header.
pub(crate) struct Entry {
    pub id: u64,
    pub shape: Shape,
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
    fn read_entries(r: &mut Reader<'a>) -> Result<Vec<Entry>, LoadError> {
        let mut entries = Vec::new();
        for _ in 0..r.count()? {
            let (id, storage) = (r.u64()?, r.u8()?);
            if storage != PACKED {
                return Err(LoadError::UnknownStorage { id, storage });
            }
            entries.push(Entry {
                id,
                shape: Shape::decode(r)?,
            });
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

    #[inline(never)]
    pub fn read(bytes: &'a [u8]) -> Result<Parsed<'a>, LoadError> {
        let r = &mut Reader::new(bytes);
        if r.take(MAGIC.len()).ok() != Some(MAGIC) {
            return Err(LoadError::NotASave);
        }
        let saved = r.u32()?;
        if !(3..=VERSION).contains(&saved) {
            return Err(LoadError::Version { saved });
        }
        let (identity, hz, chance) = (Identity::decode(r)?, r.u32()?, r.u64()?);
        if chance != CHANCE_ID {
            return Err(LoadError::Chance {
                saved: chance,
                current: CHANCE_ID,
            });
        }
        let args_shape = Shape::decode(r)?;
        let columns = Self::read_entries(r)?;
        let resources = Self::read_entries(r)?;
        let (tick, seed, args, allocator) = (r.u64()?, r.u64()?, r.bytes()?, r.bytes()?);
        let column_rows = Self::read_sections(r, columns.len())?;
        let resource_values = Self::read_sections(r, resources.len())?;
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
    /// Reads a save's metadata, refusing malformed sections through the save reader.
    pub fn inspect(bytes: &[u8]) -> Result<SaveHeader, LoadError> {
        let p = Parsed::read(bytes)?;
        Ok(SaveHeader {
            identity: p.identity,
            tick: crate::Tick(p.tick),
            seed: p.seed,
            arguments: p.args.to_vec(),
            description: crate::Description {
                arguments: p.args_shape,
                columns: p.columns.into_iter().map(|e| (e.id, e.shape)).collect(),
                resources: p.resources.into_iter().map(|e| (e.id, e.shape)).collect(),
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
    /// since the last one: each page caches the sum of its rows' hashes.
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
            .map(|slot| schema.resources[*slot])
        {
            w.u64(resource.id);
            w.u8(PACKED);
            (resource.shape)().encode(w);
        }
        w.u64(world.tick);
        w.u64(world.seed);
        w.section(|w| (self.calls.encode_args)(&*self.args, w));
        w.section(|w| world.store.encode_allocator(w, at));
        for slot in &schema.saved {
            w.section(|w| columns[*slot].encode(w, at));
        }
        for slot in &schema.resources_by_id {
            w.section(|w| world.resources.encode(*slot, w));
        }
        let outbox = world.outbox.borrow();
        w.section(|w| self.pending().encode(w));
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
        Self::load_with::<G>(bytes, None, None)
    }

    /// As [`Sim::load`], with a behaviour broken on purpose from the start.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn load_seeded<G: Game>(bytes: &[u8], fault: Fault) -> Result<Sim, LoadError> {
        Self::load_with::<G>(bytes, Some(fault), None)
    }

    /// As [`Sim::load`], with a behaviour of the hierarchy broken on purpose from
    /// the start.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn load_hier_seeded<G: Game>(
        bytes: &[u8],
        fault: crate::HierFault,
    ) -> Result<Sim, LoadError> {
        Self::load_with::<G>(bytes, None, Some(fault))
    }

    fn load_with<G: Game>(
        bytes: &[u8],
        fault: Option<Fault>,
        hier: Option<crate::HierFault>,
    ) -> Result<Sim, LoadError> {
        Self::load_calls(bytes, Calls::of::<G>(), fault, hier)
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
            entry.shape.evolved(&current, entry.id, &mut wire)?;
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
            let mut wire = Wire::default();
            entry
                .shape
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
    ) -> Result<Sim, LoadError> {
        let p = Parsed::read(bytes)?;
        let schema = Rc::new(Schema::new((calls.registration)()).map_err(LoadError::Registration)?);
        let world = Self::load_world(&p, &schema, fault, hier)?;
        let mut sim = Sim::over(calls, world, p.identity).map_err(LoadError::Registration)?;
        let mut wire = Wire::default();
        p.args_shape.evolved(&(calls.args_shape)(), 0, &mut wire)?;
        sim.args = sim.decode_args(p.args, &wire)?;
        // A queued change of arguments was encoded under the save's schema too: it
        // is read under that schema, and kept as this build encodes it.
        let keep = sim.world.store.work().fault(Fault::KeepQueuedArguments);
        let mut pending = Pending::read(p.input, p.version)?;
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
        sim.args_paused = sim.pause_value(&*sim.args);
        sim.refresh_pause();
        sim.rebuild_derived();
        let at = sim.world.store.revision();
        sim.epochs.start_over(at, &sim.world.hier);
        Ok(sim)
    }
}
