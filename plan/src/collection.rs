//! The selected collection envelope (LLP 1172.026.006 §8).
//!
//! Reading checks envelope framing through the declaration first. No-port and
//! in-place refusals then take precedence over the body. Open frames the body
//! and its referenced table prefix, then checks shape, key, region and guard.
//! It checks each site's action, statement and argument ranges, and result slot
//! existence, ownership and uniqueness before ordinary v6 decoding. An ordinary
//! body error takes precedence over the checks on the decoded plan. Those
//! check the list's Virtualized binding, statement boundaries and uniqueness,
//! argument code, and outcome type, in that order.

use crate::bytes::{Reader, Writer, MAX_COUNT};
use crate::{
    ActionsId, BindingKind, Code, FieldsId, Opcode, Operand, Plan, PlanError, RegionKind,
    RegionsId, SlotsId, TypeKind, TypesId, EXTENDED_FORMAT_DIGEST, FORMAT_DIGEST, FORMAT_VERSION,
};
use std::collections::HashSet;

include!(concat!(env!("OUT_DIR"), "/collection.rs"));

/// A collection write and the expression that supplies its argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteSite {
    /// Action containing the site.
    pub action: ActionsId,
    /// Byte offset of a distinct instruction from the start of the action body.
    pub statement_offset: u32,
    /// Operation issued at the site.
    pub operation: Operation,
    /// Whole, independently assembled argument expression in the code pool.
    pub argument: Code,
    /// Dedicated, arm-independent slot of type `option<Failure>`.
    pub result: Option<SlotsId>,
}

/// An origin collection and its one list region.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    /// Collection name used in refusals.
    pub name: String,
    /// Record type of a row.
    pub shape: TypesId,
    /// Key field of that record.
    pub key: FieldsId,
    /// Authority ordinal. The slice admits [`ORIGIN`].
    pub authority: u8,
    /// Order ordinals. The slice admits one [`KEY_ASCENDING`] entry.
    pub order: Vec<u8>,
    /// Repeated region under the collection list node.
    pub region: RegionsId,
    /// Estimated row height.
    pub pitch: f64,
    /// Write sites in compiler order.
    pub sites: Vec<WriteSite>,
}

/// The purpose for which the caller reads an envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Open the plan with a collection port.
    Open,
    /// The target has no collection port.
    NoPort,
    /// Attempt an in-place structural edit, update validation or rollback.
    InPlace,
}

/// Why a collection declaration was refused.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Count,
    Name,
    Authority,
    Order,
    Pitch,
    Shape,
    Key,
    Region,
    Action,
    Statement,
    Argument,
    ResultSlot,
    BodyGuard,
    TooLarge,
    NoPort,
    ReplaceWhole,
    Declaration(PlanError),
}

/// A malformed wire record or a refusal that identifies the collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Bad framing or invalid v6 body.
    Format(PlanError),
    /// Refusal for a named collection.
    Collection {
        /// The declared name.
        name: String,
        /// The invalid field or unavailable operation.
        reason: Refusal,
    },
}

impl From<PlanError> for Error {
    fn from(error: PlanError) -> Self {
        Self::Format(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (name, reason) = match self {
            Self::Format(error) => return error.fmt(f),
            Self::Collection { name, reason } => (name, reason),
        };
        let fix = match reason {
            Refusal::Count => "declare exactly one collection",
            Refusal::Name => "supply a nonempty collection name within the wire limit",
            Refusal::Authority => "use origin authority",
            Refusal::Order => "use one ascending order by the key",
            Refusal::Pitch => "supply a finite positive estimated item height",
            Refusal::Shape => "reference a record type in the plan",
            Refusal::Key => "reference a string field of the collection record",
            Refusal::Region => {
                "reference a repeated region directly under a list with virtualized=true"
            }
            Refusal::Action => "reference an action in the plan",
            Refusal::Statement => "supply a distinct instruction offset within the action body",
            Refusal::Argument => "reference a whole argument expression in the code pool",
            Refusal::ResultSlot => "use a dedicated root option<Failure> slot or omit the outcome",
            Refusal::BodyGuard => "re-encode the collection operation with its declaration",
            Refusal::TooLarge => "reduce the declaration or inner plan to fit the envelope",
            Refusal::NoPort => "select a target with a collection port",
            Refusal::ReplaceWhole => "replace the whole collection plan",
            Refusal::Declaration(error) => {
                return write!(
                    f,
                    "collection {name:?}: re-encode the declaration ({error})"
                );
            }
        };
        write!(f, "collection {name:?}: {fix}")
    }
}

impl std::error::Error for Error {}

fn named(name: &str, reason: Refusal) -> Error {
    Error::Collection {
        name: name.to_owned(),
        reason,
    }
}

/// A validated collection declaration and its inner plan.
#[derive(Debug, PartialEq)]
pub struct CollectionPlan {
    plan: Plan,
    declaration: Declaration,
}

impl CollectionPlan {
    /// Encode one collection around a running GUI plan.
    pub fn encode(plan: &Plan, declarations: &[Declaration]) -> Result<Vec<u8>, Error> {
        let first = declarations.first().ok_or(PlanError::BadCount(0))?;
        if declarations.len() != 1 {
            return Err(named(&first.name, Refusal::Count));
        }
        first.validate()?;
        if !plan.snapshot_entry.is_empty() {
            return Err(PlanError::WrongEntry.into());
        }
        if plan.surface == "terminal" {
            return Err(PlanError::WrongSurface {
                plan: "terminal".into(),
                host: "gui",
            }
            .into());
        }
        let mut body = plan.encode();
        let at = Body::read(&body)?.check(first, RegionKind::Each as u8)?;
        plan.validate()?;
        first.check_decoded(plan)?;
        body[at] = COLLECTION_EACH;

        let mut block = Writer::default();
        block.u8(1);
        block.string(&first.name);
        first.write_fields(&mut block);
        let mut envelope = Writer::default();
        envelope.bytes(MAGIC);
        envelope.u64(DIGEST);
        for part in [block.into_vec(), body] {
            envelope
                .u32(u32::try_from(part.len()).map_err(|_| named(&first.name, Refusal::TooLarge))?);
            envelope.bytes(&part);
        }
        Ok(envelope.into_vec())
    }

    /// Read the declaration before admitting or decoding the body.
    pub fn decode(bytes: &[u8], admission: Admission) -> Result<Self, Error> {
        let mut reader = Reader::new(bytes);
        if reader.bytes(4)? != MAGIC {
            return Err(PlanError::BadMagic.into());
        }
        let digest = reader.u64()?;
        if digest != DIGEST {
            return Err(PlanError::FormatDigestMismatch {
                expected: DIGEST,
                actual: digest,
            }
            .into());
        }
        let len = reader.u32()? as usize;
        let declaration = Declaration::read_block(reader.bytes(len)?)?;
        match admission {
            Admission::Open => {}
            Admission::NoPort => return Err(named(&declaration.name, Refusal::NoPort)),
            Admission::InPlace => return Err(named(&declaration.name, Refusal::ReplaceWhole)),
        }
        let len = reader.u32()? as usize;
        let body = reader.bytes(len)?;
        if !reader.is_empty() {
            return Err(PlanError::TrailingBytes(reader.remaining()).into());
        }
        let at = Body::read(body)?.check(&declaration, COLLECTION_EACH)?;
        let mut ordinary = body.to_vec();
        ordinary[at] = RegionKind::Each as u8;
        let plan = Plan::decode(&ordinary)?;
        declaration.check_decoded(&plan)?;
        Ok(Self { plan, declaration })
    }

    /// Borrow the validated inner plan. The collection region has the
    /// ordinary `Each` kind here. Route it by the declaration's region ID.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Borrow the validated declaration.
    pub fn declaration(&self) -> &Declaration {
        &self.declaration
    }
}

impl Declaration {
    fn read_block(bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = Reader::new(bytes);
        let count = reader.u8()?;
        if count == 0 {
            return Err(PlanError::BadCount(0).into());
        }
        let name = reader.str()?;
        if count != 1 {
            return Err(named(name, Refusal::Count));
        }
        let declaration = Self::read_fields(&mut reader, name)
            .map_err(|error| named(name, Refusal::Declaration(error)))?;
        if !reader.is_empty() {
            return Err(named(
                name,
                Refusal::Declaration(PlanError::TrailingBytes(reader.remaining())),
            ));
        }
        declaration.validate()?;
        Ok(declaration)
    }

    fn validate(&self) -> Result<(), Error> {
        let bad = |reason| named(&self.name, reason);
        if self.name.is_empty() || self.name.len() > MAX_COUNT {
            return Err(bad(Refusal::Name));
        }
        if self.authority != ORIGIN {
            return Err(bad(Refusal::Authority));
        }
        if self.order != [KEY_ASCENDING] {
            return Err(bad(Refusal::Order));
        }
        if !self.pitch.is_finite() || self.pitch <= 0.0 {
            return Err(bad(Refusal::Pitch));
        }
        if self.sites.len() > MAX_COUNT {
            return Err(bad(Refusal::TooLarge));
        }
        Ok(())
    }

    fn check_decoded(&self, plan: &Plan) -> Result<(), Error> {
        let region = || named(&self.name, Refusal::Region);
        let list = plan.region(self.region).parent.ok_or_else(region)?;
        let virtualized = plan
            .node(list)
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(|binding| binding.kind == BindingKind::Prop && binding.id == VIRTUALIZED_PROP)
            .last();
        if !virtualized.is_some_and(|binding| {
            plan.code(binding.expr) == [Opcode::Bool as u8, 1, Opcode::Return as u8]
        }) {
            return Err(region());
        }

        let statement = || named(&self.name, Refusal::Statement);
        let mut sites: Vec<_> = self
            .sites
            .iter()
            .map(|s| (s.action.0, s.statement_offset as usize))
            .collect();
        sites.sort_unstable();
        for action_sites in sites.chunk_by(|a, b| a.0 == b.0) {
            let body = plan.action(ActionsId(action_sites[0].0)).body;
            let mut code = Reader::new(plan.code(body));
            for &(_, offset) in action_sites {
                while code.position() < offset {
                    instruction(&mut code).ok_or_else(statement)?;
                }
                if code.position() != offset {
                    return Err(statement());
                }
                instruction(&mut code).ok_or_else(statement)?;
            }
        }

        let argument = || named(&self.name, Refusal::Argument);
        let mut args: Vec<_> = self.sites.iter().map(|s| s.argument).collect();
        args.sort_unstable_by_key(|c| (c.offset, c.len));
        args.dedup();
        let mut pool = Reader::new(&plan.code);
        for code in args {
            while pool.position() < code.offset as usize {
                read_unit(&mut pool).ok_or_else(argument)?;
            }
            // An empty action can be just Return. An argument leaves a value.
            if code.len == 1
                || pool.position() != code.offset as usize
                || read_unit(&mut pool) != Some(code.len as usize)
            {
                return Err(argument());
            }
            plan.check_code(code).map_err(|_| argument())?;
        }

        for slot in self.sites.iter().filter_map(|site| site.result) {
            if !is_outcome_type(plan, plan.slot(slot).ty) {
                return Err(named(&self.name, Refusal::ResultSlot));
            }
        }
        Ok(())
    }
}

// Use the ordinary validator's generated opcode layouts to find boundaries.
fn instruction(reader: &mut Reader<'_>) -> Option<Opcode> {
    let op = Opcode::from_wire(reader.u8().ok()?)?;
    for operand in op.operands() {
        let width = match operand {
            Operand::U8 | Operand::Enum(_) => 1,
            Operand::U16 => 2,
            Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
            Operand::F64 => 8,
        };
        reader.bytes(width).ok()?;
    }
    Some(op)
}

fn read_unit(reader: &mut Reader<'_>) -> Option<usize> {
    let start = reader.position();
    while instruction(reader)? != Opcode::Return {}
    Some(reader.position() - start)
}

fn is_outcome_type(plan: &Plan, ty: TypesId) -> bool {
    let option = plan.type_(ty);
    let Some(failure) = option.elem.map(|id| plan.type_(id)) else {
        return false;
    };
    option.kind == TypeKind::Option
        && failure.kind == TypeKind::Record
        && plan.str(failure.name) == "Failure"
        && failure.fields.len == 3
        && failure
            .fields
            .iter()
            .zip(["code", "message", "reason"])
            .all(|(id, name)| {
                let field = plan.field(id);
                let ty = plan.type_(field.ty);
                plan.str(field.name) == name && ty.kind == TypeKind::String && ty.fields.len == 0
            })
}

fn read_sites(reader: &mut Reader<'_>) -> Result<Vec<WriteSite>, PlanError> {
    let count = reader.count()?;
    (0..count).map(|_| WriteSite::read_fields(reader)).collect()
}

// Inspect only the v6 rows needed to resolve declaration references. The
// ordinary decoder still reads and validates the entire normalized body.
struct Body<'a> {
    tables: [&'a [u8]; ROW_WIDTHS.len()],
    code_len: usize,
    regions_at: usize,
}

impl<'a> Body<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self, PlanError> {
        let mut reader = Reader::new(bytes);
        if reader.bytes(4)? != crate::MAGIC {
            return Err(PlanError::BadMagic);
        }
        let version = reader.u32()?;
        if version != FORMAT_VERSION {
            return Err(PlanError::UnsupportedVersion(version));
        }
        let digest = reader.u64()?;
        if digest != FORMAT_DIGEST && digest != EXTENDED_FORMAT_DIGEST {
            return Err(PlanError::FormatDigestMismatch {
                expected: FORMAT_DIGEST,
                actual: digest,
            });
        }
        reader.bytes(16)?; // Kernel schema and compiler identity.
        for &string in HEADER_STRINGS {
            let len = if string { reader.count()? } else { 4 };
            reader.bytes(len)?;
        }
        for _ in 0..reader.count()? {
            let len = reader.count()?;
            reader.bytes(len)?;
        }
        let code_len = reader.count()?;
        reader.bytes(code_len)?;
        let data_len = reader.count()?;
        reader.bytes(data_len)?;

        let mut tables = [&[][..]; ROW_WIDTHS.len()];
        let mut regions_at = 0;
        for (index, (rows, width)) in tables.iter_mut().zip(ROW_WIDTHS).enumerate() {
            let count = reader.count()?;
            if index == REGIONS {
                regions_at = reader.position();
            }
            let len = count
                .checked_mul(width)
                .ok_or(PlanError::BadCount(count as u32))?;
            *rows = reader.bytes(len)?;
        }
        Ok(Self {
            tables,
            code_len,
            regions_at,
        })
    }

    fn row(&self, table: usize, id: u32) -> Option<&[u8]> {
        let width = ROW_WIDTHS[table];
        let index = id as usize;
        (index < self.tables[table].len() / width)
            .then(|| &self.tables[table][index * width..][..width])
    }

    fn check(&self, decl: &Declaration, expected_kind: u8) -> Result<usize, Error> {
        let bad = |reason| named(&decl.name, reason);
        let shape = self
            .row(TYPES, decl.shape.0)
            .ok_or_else(|| bad(Refusal::Shape))?;
        if shape[TYPES_KIND] != TypeKind::Record as u8 {
            return Err(bad(Refusal::Shape));
        }
        let first_field = word(shape, TYPES_FIELDS);
        let field_count = word(shape, TYPES_FIELDS + 4);
        let key = self
            .row(FIELDS, decl.key.0)
            .ok_or_else(|| bad(Refusal::Key))?;
        if !decl
            .key
            .0
            .checked_sub(first_field)
            .is_some_and(|i| i < field_count)
            || !self
                .row(TYPES, word(key, FIELDS_TY))
                .is_some_and(|ty| ty[TYPES_KIND] == TypeKind::String as u8)
        {
            return Err(bad(Refusal::Key));
        }
        let region = self
            .row(REGIONS, decl.region.0)
            .ok_or_else(|| bad(Refusal::Region))?;
        let parent = word(region, REGIONS_PARENT);
        let kind = region[REGIONS_KIND];
        if (kind != RegionKind::Each as u8 && kind != COLLECTION_EACH)
            || !self
                .row(NODES, parent)
                .is_some_and(|node| node[NODES_NODE_TYPE] == LIST_NODE)
        {
            return Err(bad(Refusal::Region));
        }
        if kind != expected_kind {
            return Err(bad(Refusal::BodyGuard));
        }
        let mut results = HashSet::new();
        for site in &decl.sites {
            let action = self
                .row(ACTIONS, site.action.0)
                .ok_or_else(|| bad(Refusal::Action))?;
            if site.statement_offset >= word(action, ACTIONS_BODY + 4) {
                return Err(bad(Refusal::Statement));
            }
            if site.argument.len == 0
                || u64::from(site.argument.offset) + u64::from(site.argument.len)
                    > self.code_len as u64
            {
                return Err(bad(Refusal::Argument));
            }
            if let Some(id) = site.result {
                let slot = self
                    .row(SLOTS, id.0)
                    .ok_or_else(|| bad(Refusal::ResultSlot))?;
                if word(slot, SLOTS_OWNER) != u32::MAX || !results.insert(id) {
                    return Err(bad(Refusal::ResultSlot));
                }
            }
        }
        Ok(self.regions_at + decl.region.0 as usize * ROW_WIDTHS[REGIONS] + REGIONS_KIND)
    }
}

fn word(row: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(row[offset..offset + 4].try_into().unwrap())
}
