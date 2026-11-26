use super::*;
use crate::data::{LoadReport, Migration};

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
            calls,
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
    fn(&[u8], &Schema, Calls, &[Migration], &mut LoadReport, u8) -> Result<Vec<u8>, LoadError>;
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
    pub(super) load: PrepareLoad,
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
        #[cfg(debug_assertions)]
        schema
            .check_layouts((calls.args_shape)())
            .map_err(LoadError::Registration)?;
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
        #[cfg(debug_assertions)]
        schema
            .check_layouts((calls.args_shape)())
            .map_err(LoadError::Registration)?;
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
    #[cfg(all(test, debug_assertions))]
    work: &'a super::LoadWork,
}
impl<'a> Plan<'a> {
    fn new(
        id: u64,
        old: &'a Shape,
        steps: &'a [Migration],
        _schema: &'a Schema,
    ) -> Result<Self, LoadError> {
        let mut p = Self {
            id,
            old,
            now: old.clone(),
            steps: Vec::new(),
            removed: false,
            convert: None,
            #[cfg(all(test, debug_assertions))]
            work: &_schema.registration.load_work,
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
    fn finish<const REPORT: bool>(&mut self, now: Shape) -> Result<Wire, DecodeError> {
        let mut wire = Wire::default();
        self.now.evolved(&now, self.id, &mut wire)?;
        if REPORT {
            self.convert = Some(std::mem::replace(&mut self.now, now));
        }
        Ok(wire)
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
            if removed {
                #[cfg(all(test, debug_assertions))]
                if self.work.scan_removed {
                    let count: u64 = a
                        .fields
                        .iter()
                        .map(|f| report.field_counted(id, f.tag, false, false, true))
                        .sum();
                    self.work.removed.set(self.work.removed.get() + count);
                    return Ok(());
                }
                let _count = report.removed_fields(id, &a.fields);
                #[cfg(all(test, debug_assertions))]
                self.work.removed.set(self.work.removed.get() + _count);
                return Ok(());
            }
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
    calls: Calls,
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
    let p = Parsed::read_registered(bytes, schema)?;
    let store = Store::new(64, vec![]);
    let allocator = store.decode_allocator(&mut Reader::new(p.allocator))?;
    let mut args = Plan::new(
        crate::data::record_id(&p.args_shape),
        &p.args_shape,
        steps,
        schema,
    )?;
    let queued_wire = args.finish::<REPORT>((calls.args_shape)())?;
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
    pending.validate(crate::Tick(p.tick), &moves)?;
    for bytes in pending.arguments() {
        if fault != 7 {
            *bytes = argument(bytes)?;
            if REPORT && fault != 12 {
                settle_queued(calls, bytes, &Wire::default(), !queued_wire.is_empty())?;
            }
        }
    }
    pending.migrate_content(steps);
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
            let mut plan = Plan::new(entry.id, shape, steps, schema)?;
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
    for entries in [&mut columns, &mut resources] {
        crate::data::shared_sort_by_key(entries, |e| e.0);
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
