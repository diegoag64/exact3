//! Resolving a bundle against the build (LLP 1183.004 K16, K32): each carried
//! schema evolves to the build's in each role the build has it in, or the bundle
//! is refused; each row is converted to the build's layout by `Shape::convert`,
//! which places each hole by its path and reads nothing under one; and every row
//! is decoded by the build's typed reader with its holes filled by distinct
//! probes, each found again at its path, and must encode to the bytes it was
//! read from, before the value is installed. Every index, count and order the
//! bundle holds is checked before it is used, so the work is in proportion to
//! its bytes. What is derived is held beside the bundle and never encoded.

use crate::bundle::{Bundle, Part, Source, Table, FORMAT};
use crate::refusal as no;
use crate::{Resolved, ResolvedPart, ResolvedTable, Scenes, Seed};
use exact_game_core::authoring::{Authored, Listing};
use exact_game_core::data::refusal::Fragment;
use exact_game_core::data::{self, Bytes, DecodeError, Hole, Placed, Reader, Shape, Wire, Writer};
use exact_game_core::{Data, Entity, Registration};

/// Decodes one value of a listed type from exactly these bytes with the build's
/// typed reader, and appends its canonical encoding.
type Check = fn(&[u8], &mut Writer) -> Result<(), DecodeError>;

fn check<T: Data>(bytes: &[u8], to: &mut Writer) -> Result<(), DecodeError> {
    data::decode::<T>(bytes)?.encode(to);
    Ok(())
}

/// A listed type as a resolve takes it from the game's one list: its record's
/// id, whether it is a table's row type or a parameter record, its shape with
/// its capacities, its typed reader, and a parameter record's probe.
struct Typed {
    id: u64,
    row: bool,
    shape: Shape,
    check: Check,
    probe: Vec<u8>,
}

#[derive(Default)]
struct Types(Vec<Typed>);

impl Types {
    fn push<T: Data>(&mut self, row: bool, probe: Vec<u8>) {
        let shape = T::shape();
        let id = match &shape {
            Shape::Record(r) => r.id,
            _ => 0,
        };
        let check = check::<T>;
        self.0.push(Typed {
            id,
            row,
            shape,
            check,
            probe,
        });
    }

    fn find(&self, id: u64, row: bool) -> Option<usize> {
        self.0.iter().position(|t| t.id == id && t.row == row)
    }
}

impl Listing for Types {
    fn looks<T: exact_game_core::authoring::LookRow>(&mut self) {}
    fn params<T: Data>(&mut self, probe: fn() -> T) {
        self.push::<T>(false, data::encode(&probe()));
    }
    fn rows<T: exact_game_core::authoring::TableRow>(&mut self) {
        self.push::<T>(true, Vec::new());
    }
}

/// The build's shape a carried schema is read as in one role, and whether the
/// bundle's differs from it.
struct Target {
    now: Shape,
    differs: bool,
}

/// A carried schema: as baked, and as the build has it as a saved column and
/// as a listed type. A type may be both; each use is checked against its role.
struct Carried {
    id: u64,
    old: Option<Shape>,
    column: Option<Target>,
    listed: Option<Target>,
}

/// What a refused value's reader said, in words a delivery holds no sentence for.
pub(crate) fn why(e: &DecodeError) -> &'static str {
    match e {
        DecodeError::UnknownField { .. } => "a field it holds was removed",
        DecodeError::MissingField { .. } => "a field added since has no default",
        DecodeError::UnknownVariant { .. } => "a variant it holds was removed",
        DecodeError::TooLong { .. } => "a string or sequence is over its capacity",
        DecodeError::Reshaped { .. } => "a field or variant has another shape",
        DecodeError::End { .. } | DecodeError::Invalid { .. } => "its bytes are not a value",
    }
}

const UNCANONICAL: &str = "its bytes are not its value's canonical encoding";

/// Resolves a bundle against the build: the resolve function a game registers,
/// `Registration::supplied::<Scenes>(scene::resolve::<Authored>)`, with the list
/// of its prefabs' parameter records and its tables' row types. Refused, each
/// naming the part or table and the column, type or hole, before the value is
/// installed: another format or tick rate; a schema the build has no type of or
/// that does not evolve to the build's; an index, count or order no bake writes;
/// a hole whose place or source the build's value no longer has; a parameter
/// field that can hold more than its place; a row the build's reader refuses
/// with its holes filled by probes, or whose bytes are not its canonical
/// encoding.
pub fn resolve<A: Authored>(scenes: Scenes, reg: &Registration) -> Result<Scenes, Fragment> {
    resolve_with::<A>(scenes, reg, None, Some(&EVOLUTION))
}

/// [`resolve`] with a behaviour broken, for the check that must refuse it.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn resolve_seeded<A: Authored, const SEED: u8>(
    scenes: Scenes,
    reg: &Registration,
) -> Result<Scenes, Fragment> {
    resolve_with::<A>(scenes, reg, Seed::of(SEED), Some(&EVOLUTION))
}

/// Resolves content baked with this build's wire shapes, retaining all row and
/// hole validation. Refuses other shapes with the rebake; a host that accepts
/// bundles from other builds registers [`resolve`] instead.
pub fn resolve_current<A: Authored>(
    scenes: Scenes,
    reg: &Registration,
) -> Result<Scenes, Fragment> {
    resolve_with::<A>(scenes, reg, None, None)
}

type Convert = for<'s> fn(
    &Shape,
    &'s Shape,
    &mut Reader,
    &[Hole],
    &mut Writer,
    &mut Vec<Placed<'s>>,
) -> Result<(), DecodeError>;

struct Evolution {
    shape: fn(&[u8]) -> Result<Shape, DecodeError>,
    check: fn(&Shape, &Shape, u64) -> Result<(), DecodeError>,
    convert: Convert,
}

const EVOLUTION: Evolution = Evolution {
    shape: |bytes| {
        let mut r = Reader::new(bytes);
        let shape = Shape::decode(&mut r)?;
        r.finish()?;
        Ok(shape)
    },
    check: |old, now, id| old.evolved(now, id, &mut Wire::default()),
    convert: |old, now, r, holes, out, placed| {
        old.convert(now, r, holes, &mut Bytes::Write(out), placed)
    },
};

fn resolve_with<A: Authored>(
    scenes: Scenes,
    reg: &Registration,
    seed: Option<Seed>,
    evolution: Option<&Evolution>,
) -> Result<Scenes, Fragment> {
    let bundle = &*scenes.bundle;
    if bundle.format != FORMAT {
        return Err(no::format(bundle.format, FORMAT));
    }
    if bundle.hz != reg.tick_rate() {
        return Err(no::rate(bundle.hz, reg.tick_rate()));
    }
    let mut types = Types::default();
    A::list(&mut types);
    let carried = carried(bundle, reg, &types, seed, evolution)?;
    let mut r = Resolving {
        reg,
        evolution,
        types: &types,
        carried: &carried,
        seed,
        batches: (0..carried.len()).map(|_| Batch::default()).collect(),
        resolved: Resolved::default(),
    };
    sorted(bundle.parts.iter().map(|p| p.id), "parts sorted by id")?;
    sorted(
        bundle.tables.iter().map(|t| t.row),
        "tables sorted by row type",
    )?;
    for part in &bundle.parts {
        let resolved = r.part(part)?;
        r.resolved.parts.push(resolved);
    }
    r.validate()?;
    for table in &bundle.tables {
        let resolved = r.table(table)?;
        r.resolved.tables.push(resolved);
    }
    #[cfg(debug_assertions)]
    r.resolved.seed.set(seed);
    Ok(Scenes {
        bundle: scenes.bundle,
        resolved: std::rc::Rc::new(r.resolved),
    })
}

fn sorted(ids: impl Iterator<Item = u64>, what: &'static str) -> Result<(), Fragment> {
    let mut last = None;
    for id in ids {
        if last.is_some_and(|l| l >= id) {
            return Err(no::malformed(what));
        }
        last = Some(id);
    }
    Ok(())
}

/// Each carried schema against the build's, in each role the build has it in.
fn carried(
    bundle: &Bundle,
    reg: &Registration,
    types: &Types,
    seed: Option<Seed>,
    evolution: Option<&Evolution>,
) -> Result<Vec<Carried>, Fragment> {
    sorted(bundle.schemas.iter().map(|s| s.id), "schemas sorted by id")?;
    let mut out = Vec::with_capacity(bundle.schemas.len());
    for schema in &bundle.schemas {
        let id = schema.id;
        let old = evolution
            .map(|e| (e.shape)(&schema.shape))
            .transpose()
            .map_err(|_| no::malformed("a schema"))?;
        let target = |now: Shape| {
            let mut current = Writer::new();
            now.encode(&mut current);
            let differs = current.as_bytes() != &schema.shape[..];
            if differs {
                let evolution = evolution
                    .ok_or_else(|| no::evolve(id, "this page accepts only its own shapes"))?;
                let old = old.as_ref().expect("conversion reads the carried shape");
                let evolved = (evolution.check)(old, &now, id);
                evolved.map_err(|e| no::evolve(id, why(&e)))?;
                #[cfg(debug_assertions)]
                if seed == Some(Seed::DefaultAtSchema) && seeds::undefaulted(old, &now) {
                    return Err(no::evolve(id, "a field added since has no default"));
                }
            }
            Ok(Target { now, differs })
        };
        let listed = types.0.iter().find(|t| t.id == id);
        let column = reg.saved_column(id).map(|(_, shape)| shape);
        let seeded = cfg!(debug_assertions) && seed == Some(Seed::ListedNoColumn);
        let column = column.filter(|_| !(seeded && listed.is_some()));
        if listed.is_none() && column.is_none() {
            return Err(no::unknown(id));
        }
        out.push(Carried {
            id,
            column: column.map(target).transpose()?,
            listed: listed.map(|t| target(t.shape.clone())).transpose()?,
            old,
        });
    }
    Ok(out)
}

/// The rows of one column, with their holes filled by probes, for one decode
/// by the build's typed reader: their bytes, and each row's part, node and end.
#[derive(Default)]
struct Batch {
    bytes: Vec<u8>,
    rows: Vec<(u64, u32, usize)>,
}

struct Resolving<'a> {
    reg: &'a Registration,
    evolution: Option<&'a Evolution>,
    types: &'a Types,
    carried: &'a [Carried],
    seed: Option<Seed>,
    batches: Vec<Batch>,
    resolved: Resolved,
}

/// A parameter record's probe, and each field's tag, span in it and shape.
type Probe<'a> = (&'a [u8], Vec<(u32, usize, usize, &'a Shape)>);

impl Resolving<'_> {
    /// Whether a seed is planted: never in a release build, which holds none.
    fn has(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    fn part(&mut self, part: &Part) -> Result<ResolvedPart, Fragment> {
        let types = self.types;
        if !part.prefab && part.params != 0 {
            return Err(no::malformed("a scene takes no parameters"));
        }
        let probe = match part.params {
            0 => None,
            id => {
                let found = types
                    .find(id, false)
                    .ok_or_else(|| no::params(part.id, id))?;
                Some(spans(&types.0[found])?)
            }
        };
        let nodes = node_of_rows(part)?;
        let fields = probe
            .as_ref()
            .map(|(_, f)| f.iter().map(|f| (f.0, f.3.clone())));
        let mut out = ResolvedPart {
            rows: Vec::with_capacity(part.rows.len()),
            holes: Vec::with_capacity(part.holes.len()),
            fields: fields.map_or_else(Vec::new, |f| f.collect()),
        };
        let mut next = 0;
        for (r, row) in part.rows.iter().enumerate() {
            let node = nodes[r];
            let first = next;
            while part.holes.get(next).is_some_and(|h| h.row == r as u32) {
                next += 1;
            }
            let holes = &part.holes[first..next];
            let carried = self.carried.get(row.column as usize);
            let found = carried.and_then(|c| Some((c, c.column.as_ref()?)));
            let (carried, target) = found.ok_or(no::malformed("a row's column a saved column"))?;
            let column = carried.id;
            let failed = |why: &'static str| no::hole(part.id, node, column, why);
            let mut paths: Vec<Hole> = holes.iter().map(|h| &h.path[..]).zip(0..).collect();
            data::shared_sort_by(&mut paths, |a, b| a.cmp(b));
            let (mut placed, mut literal) = (Vec::with_capacity(holes.len()), Writer::new());
            let converted = self.convert(
                carried,
                target,
                &row.bytes,
                &paths,
                &mut placed,
                &mut literal,
            );
            let converted = converted.map_err(|e| match e {
                DecodeError::Invalid { what, .. } if what.starts_with("a hole") => {
                    failed("names a place this build's value does not have")
                }
                e => no::row(part.id, node, column, why(&e)),
            })?;
            // The bundle holds a row's holes in the order of their places in it.
            if placed.iter().any(|p| p.hole != p.met) {
                return Err(no::malformed("holes sorted by row, then by place"));
            }
            for p in &placed {
                let source = holes[p.hole as usize].source;
                self.source(part, &probe, source, p.shape).map_err(failed)?;
                if let (Source::Param(tag), Some((_, fields))) = (source, &probe) {
                    let field = fields.iter().find(|f| f.0 == tag).expect("a checked field");
                    let fit = fits(field.3, p.shape) || self.has(Seed::Unfitted);
                    fit.then_some(())
                        .ok_or_else(|| no::capacity(part.id, column, tag))?;
                }
            }
            if self.has(Seed::BakedOrder) {
                placed.sort_by_key(|p| (p.at, p.met));
            }
            let literal = converted.then(|| literal.into_bytes());
            let bytes = literal.as_deref().unwrap_or(&row.bytes);
            let at = row.column as usize;
            if !(self.has(Seed::EqualUnvalidated) && !target.differs) {
                let fill = Fill {
                    part,
                    node,
                    first,
                    holes,
                    probe: &probe,
                };
                self.fill(fill, at, target, bytes, &paths, &placed)?;
            }
            let mut placed: Vec<(usize, u32)> = placed.iter().map(|p| (p.at, p.hole)).collect();
            let literal = self.baked(carried, &row.bytes, &paths, &mut placed, literal);
            let holes = placed
                .iter()
                .map(|(at, h)| [r as u32, *at as u32, first as u32 + h]);
            out.holes.extend(holes);
            out.rows.push(literal);
        }
        if next != part.holes.len() {
            return Err(no::malformed("holes sorted by row, each in a row"));
        }
        Ok(out)
    }

    /// Converts one value to the build's layout into `out`, or, where the
    /// carried schema is the build's, reads it and writes nothing; places its
    /// holes and counts the bytes each pass read and wrote. True where it wrote.
    fn convert<'t>(
        &self,
        c: &Carried,
        t: &'t Target,
        baked: &[u8],
        paths: &[Hole],
        placed: &mut Vec<Placed<'t>>,
        out: &mut Writer,
    ) -> Result<bool, DecodeError> {
        let write = t.differs || self.has(Seed::AlwaysConvert);
        if self.has(Seed::ConvertTwice) {
            self.pass(
                c,
                t,
                baked,
                paths,
                &mut Vec::new(),
                &mut Writer::new(),
                write,
            )?;
        }
        self.pass(c, t, baked, paths, placed, out, write)?;
        Ok(write)
    }

    #[allow(clippy::too_many_arguments)]
    fn pass<'t>(
        &self,
        c: &Carried,
        t: &'t Target,
        baked: &[u8],
        paths: &[Hole],
        placed: &mut Vec<Placed<'t>>,
        out: &mut Writer,
        write: bool,
    ) -> Result<(), DecodeError> {
        let mut r = Reader::new(baked);
        if self.has(Seed::CountInBytes) {
            r.set_fault(data::CodecFault::CountInBytes);
        }
        let start = out.as_bytes().len();
        match write {
            true => (self.evolution.expect("conversion is installed").convert)(
                c.old.as_ref().expect("a carried shape"),
                &t.now,
                &mut r,
                paths,
                out,
                placed,
            )?,
            false => t.now.locate(&mut r, paths, false, placed)?,
        }
        r.finish()?;
        let (read, wrote) = (r.position() as u64, (out.as_bytes().len() - start) as u64);
        self.count(|w| match write {
            true => {
                w.read += read;
                w.written += wrote;
            }
            false => w.walked += read,
        });
        Ok(())
    }

    /// Validation's input for one row: its literal with each hole filled by a
    /// probe, distinct for each entity, found again at its path; queued for its
    /// column's typed reader.
    fn fill(
        &mut self,
        f: Fill,
        column: usize,
        target: &Target,
        bytes: &[u8],
        paths: &[Hole],
        placed: &[Placed],
    ) -> Result<(), Fragment> {
        let failed = |why| no::hole(f.part.id, f.node, self.carried[column].id, why);
        let least = self.has(Seed::LeastFill);
        let mut w = Writer::new();
        let mut spans = vec![(0, 0); placed.len()];
        let mut last = 0;
        for p in placed {
            w.raw(&bytes[last..p.at]);
            last = p.at;
            let start = w.as_bytes().len();
            match (f.holes[p.hole as usize].source, f.probe) {
                (Source::Param(tag), Some((probe, fields))) => {
                    let (_, a, b, _) = fields.iter().find(|s| s.0 == tag).expect("checked");
                    match least {
                        true => w.raw(&vec![0; b - a]),
                        false => w.raw(&probe[*a..*b]),
                    }
                }
                _ => {
                    w.u32(f.first as u32 + p.hole);
                    w.u32(u32::MAX);
                }
            }
            spans[p.hole as usize] = (start, w.as_bytes().len());
        }
        w.raw(&bytes[last..]);
        let filled = w.into_bytes();
        if !placed.is_empty() {
            let (mut r, mut found) = (Reader::new(&filled), Vec::with_capacity(placed.len()));
            let walked = target.now.locate(&mut r, paths, true, &mut found);
            let walked = walked.and_then(|()| r.finish());
            walked.map_err(|e| no::row(f.part.id, f.node, self.carried[column].id, why(&e)))?;
            self.count(|w| w.walked += r.position() as u64);
            if found
                .iter()
                .any(|p| (p.at, p.end) != spans[p.hole as usize])
            {
                return Err(failed("is not filled at the place its path names"));
            }
        }
        let batch = &mut self.batches[column];
        batch.bytes.extend_from_slice(&filled);
        batch.rows.push((f.part.id, f.node, batch.bytes.len()));
        Ok(())
    }

    /// Decodes every filled row of each column with the build's typed reader,
    /// once a column, and refuses one it refuses or that does not encode to the
    /// bytes it was read from, naming its part and node.
    fn validate(&mut self) -> Result<(), Fragment> {
        for (batch, carried) in self.batches.iter().zip(self.carried) {
            let Some(n) = u32::try_from(batch.rows.len()).ok().filter(|n| *n > 0) else {
                continue;
            };
            let mut out = Writer::new();
            let read = self.reg.read_rows(carried.id, n, &batch.bytes, &mut out);
            let read = read.expect("a carried column is the build's");
            if let Ok(read) = &read {
                self.count(|w| w.validated += *read as u64);
            }
            if read.is_ok() && (out.as_bytes() == &batch.bytes[..] || self.has(Seed::Uncanonical)) {
                continue;
            }
            // Refused: the first row refused alone names where.
            let mut start = 0;
            for &(part, node, end) in &batch.rows {
                let (row, mut one) = (&batch.bytes[start..end], Writer::new());
                start = end;
                let read = self.reg.read_rows(carried.id, 1, row, &mut one);
                match read.expect("a carried column is the build's") {
                    Err(e) => return Err(no::row(part, node, carried.id, why(&e))),
                    Ok(_) if one.as_bytes() != row => {
                        return Err(no::row(part, node, carried.id, UNCANONICAL))
                    }
                    Ok(_) => {}
                }
            }
            return Err(no::malformed("a column's rows apart and together alike"));
        }
        Ok(())
    }

    /// Under a seed, what is installed is the baked layout, or its offsets.
    fn baked(
        &self,
        c: &Carried,
        row: &[u8],
        paths: &[Hole],
        placed: &mut [(usize, u32)],
        literal: Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        let baked = self.has(Seed::BakedLayout) || self.has(Seed::BakedOffsets);
        if !baked || literal.is_none() {
            return literal;
        }
        let (mut r, mut at) = (Reader::new(row), Vec::new());
        let old = c
            .old
            .as_ref()
            .expect("a seeded conversion has a carried shape");
        let located = old.locate(&mut r, paths, false, &mut at);
        located.expect("a converted row is located");
        for p in placed.iter_mut() {
            p.0 = at.iter().find(|b| b.hole == p.1).expect("placed").at;
        }
        placed.sort_unstable();
        literal.filter(|_| self.has(Seed::BakedOffsets))
    }

    /// Whether a hole's source is one this part has, and fills its place: an
    /// entity's place for a node or the root, a parameter field of the place's
    /// shape for a parameter.
    fn source(
        &self,
        part: &Part,
        probe: &Option<Probe>,
        source: Source,
        shape: &Shape,
    ) -> Result<(), &'static str> {
        match source {
            Source::Node(n) if n as usize >= part.nodes.len() => Err("names a node the part lacks"),
            Source::Root if !part.prefab => Err("names a root, and a scene has none"),
            Source::Node(_) | Source::Root if *shape != Entity::shape() => {
                Err("stands where this build's value holds no entity")
            }
            Source::Param(tag) => {
                let fields = &probe
                    .as_ref()
                    .ok_or("names a parameter, and the part takes none")?
                    .1;
                let field = fields.iter().find(|s| s.0 == tag);
                let field = field.ok_or("names a parameter field this build's record lacks")?;
                match field.3 == shape {
                    true => Ok(()),
                    false => Err("names a parameter field whose shape is not its place's"),
                }
            }
            _ => Ok(()),
        }
    }

    fn table(&mut self, table: &Table) -> Result<ResolvedTable, Fragment> {
        let row = table.row;
        let typed = self.types.find(row, true).map(|i| &self.types.0[i]);
        let carried = self.carried.iter().find(|c| c.id == row);
        let target = carried.and_then(|c| Some((c, c.listed.as_ref()?)));
        let (Some(typed), Some((carried, target))) = (typed, target) else {
            return Err(no::unknown(row));
        };
        let n = table.keys.len();
        let ends = table
            .at
            .iter()
            .skip(1)
            .copied()
            .chain([table.rows.len() as u32]);
        let spans: Vec<(u32, u32)> = table.at.iter().copied().zip(ends).collect();
        let ordered = table.at.first().is_none_or(|a| *a == 0)
            && spans.iter().all(|(a, b)| a <= b)
            && table.at.len() == n
            && table.order.len() == n
            && table.keys.windows(2).all(|k| k[0] < k[1]);
        let mut seen = vec![false; n];
        let permutation = table.order.iter().all(|o| {
            let fresh = seen.get(*o as usize) == Some(&false);
            fresh && !std::mem::replace(&mut seen[*o as usize], true)
        });
        if !(ordered && permutation) {
            return Err(no::malformed("a table's keys sorted, its rows in order"));
        }
        let (mut rows, mut at, mut again) = (Writer::new(), Vec::new(), Writer::new());
        for (key, (a, b)) in table.keys.iter().zip(spans) {
            let baked = &table.rows[a as usize..b as usize];
            let refused = |e: DecodeError| no::table(row, *key, why(&e));
            let start = rows.as_bytes().len();
            let converted = self.convert(carried, target, baked, &[], &mut Vec::new(), &mut rows);
            let bytes = match converted.map_err(refused)? {
                true => {
                    at.push(start as u32);
                    &rows.as_bytes()[start..]
                }
                false => baked,
            };
            if !(self.has(Seed::EqualUnvalidated) && !target.differs) {
                again.clear();
                self.count(|w| w.validated += bytes.len() as u64);
                (typed.check)(bytes, &mut again).map_err(refused)?;
                if again.as_bytes() != bytes && !self.has(Seed::Uncanonical) {
                    return Err(no::table(row, *key, UNCANONICAL));
                }
            }
        }
        let converted = target.differs || self.has(Seed::AlwaysConvert);
        Ok(ResolvedTable {
            rows: converted.then(|| rows.into_bytes()),
            at,
        })
    }

    fn count(&self, _count: impl FnOnce(&mut crate::Work)) {
        #[cfg(debug_assertions)]
        {
            let mut work = self.resolved.work.get();
            _count(&mut work);
            self.resolved.work.set(work);
        }
    }
}

/// One row's place in its part, for [`Resolving::fill`].
struct Fill<'a> {
    part: &'a Part,
    node: u32,
    first: usize,
    holes: &'a [crate::bundle::Hole],
    probe: &'a Option<Probe<'a>>,
}

fn spans(typed: &Typed) -> Result<Probe<'_>, Fragment> {
    let Shape::Record(record) = &typed.shape else {
        return Err(no::params(0, typed.id));
    };
    let mut r = Reader::new(&typed.probe);
    let mut out = Vec::with_capacity(record.fields.len());
    for f in &record.fields {
        let start = r.position();
        f.shape.skip(&mut r).map_err(|_| no::params(0, typed.id))?;
        out.push((f.tag, start, r.position(), &f.shape));
    }
    Ok((&typed.probe, out))
}

/// Each row's node, from the nodes' runs of rows: in order, each node's after
/// the one before and its parent before it, every row a node's, each count
/// compared with the rows that remain before any is taken; the keyed paths in
/// node order, each a node's; and a prefab's one root, node zero, keyed by none.
fn node_of_rows(part: &Part) -> Result<Vec<u32>, Fragment> {
    let mut out = Vec::with_capacity(part.rows.len());
    for (i, node) in part.nodes.iter().enumerate() {
        let parent = node.parent == u32::MAX || (node.parent as usize) < i;
        let held = node.count as usize <= part.rows.len() - out.len();
        if node.first as usize != out.len() || !parent || !held {
            return Err(no::malformed(
                "nodes in creation order, with their rows in order",
            ));
        }
        out.extend(std::iter::repeat_n(i as u32, node.count as usize));
    }
    let n = part.nodes.len() as u64;
    let paths = part.paths.iter().map(|p| p.node as u64);
    let paths = paths.chain([n]).try_fold(None, |last: Option<u64>, node| {
        (last.is_none_or(|l| l < node) && node <= n).then_some(Some(node))
    });
    if out.len() != part.rows.len() || paths.is_none() {
        return Err(no::malformed("every row a node's, key paths by node"));
    }
    let roots = part.nodes.iter().filter(|n| n.parent == u32::MAX).count();
    match !part.prefab || roots == 1 && part.paths.first().is_none_or(|k| k.node > 0) {
        true => Ok(out),
        false => Err(no::malformed("a prefab of one root at node zero, unkeyed")),
    }
}

/// Whether a value of `inner` fits the place of `outer`, a shape equal to it:
/// at every string and sequence, a capacity no larger.
fn fits(inner: &Shape, outer: &Shape) -> bool {
    let fields = |a: &[data::Field], b: &[data::Field]| {
        a.iter().zip(b).all(|(f, g)| fits(&f.shape, &g.shape))
    };
    match (inner, outer) {
        (Shape::Str(a), Shape::Str(b)) => a.0 <= b.0,
        (Shape::Seq(i, a), Shape::Seq(o, b)) => a.0 <= b.0 && fits(i, o),
        (Shape::Option(i), Shape::Option(o)) | (Shape::Array(i, _), Shape::Array(o, _)) => {
            fits(i, o)
        }
        (Shape::Record(a), Shape::Record(b)) => fields(&a.fields, &b.fields),
        (Shape::Enum(a), Shape::Enum(b)) => {
            (a.variants.iter().zip(&b.variants)).all(|(v, w)| fields(&v.fields, &w.fields))
        }
        _ => true,
    }
}

#[cfg(debug_assertions)]
mod seeds {
    use exact_game_core::data::Shape;

    /// Whether `now` adds a field with no default anywhere `old` holds a record.
    pub fn undefaulted(old: &Shape, now: &Shape) -> bool {
        match (old, now) {
            (Shape::Record(a), Shape::Record(b)) => {
                b.fields
                    .iter()
                    .any(|f| match a.fields.iter().find(|o| o.tag == f.tag) {
                        None => f.default.is_none(),
                        Some(o) => undefaulted(&o.shape, &f.shape),
                    })
            }
            (Shape::Option(a), Shape::Option(b))
            | (Shape::Seq(a, _), Shape::Seq(b, _))
            | (Shape::Array(a, _), Shape::Array(b, _)) => undefaulted(a, b),
            (Shape::Enum(a), Shape::Enum(b)) => a.variants.iter().any(|v| {
                let w = b.variants.iter().find(|w| w.tag == v.tag);
                let pairs = |w: &exact_game_core::data::Variant| {
                    (v.fields.iter().zip(&w.fields)).any(|(x, y)| undefaulted(&x.shape, &y.shape))
                };
                w.is_some_and(pairs)
            }),
            _ => false,
        }
    }
}
