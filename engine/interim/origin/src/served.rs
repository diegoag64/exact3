//! A served collection's source (LLP 1198.001 D1, road 1): this engine asks the declared
//! source itself, under a capability of its own, when the app opens, beside the window read
//! of the stored rows. The reply's body is decoded once with `decode_bound`, converted once
//! to the collection's rows, and released as one replace of the whole
//! collection; the writer commits it in one strict batch, and its answer tells the runner's
//! origin state the outcome. A refused reply (the request's failure, a body outside the
//! shape, a row the converter refuses) releases nothing and leaves the stored rows.

use super::*;
use exact_collection_api::source::{self, Kind as ConvertKind, View};
use exact_plan::{FetchesId, FieldsRange, FieldsRow, TypesId};
use exact_runner::failure::FailureCode;

/// A capability for a served collection's request, minted by this engine's door.
#[derive(Clone, Debug)]
pub struct SourceCapability {
    ticket: Ticket,
    session: u64,
    generation: u64,
    owner: u64,
    stamp: ReplyStamp,
}

impl SourceCapability {
    pub(crate) fn info(&self) -> CapabilityInfo {
        CapabilityInfo {
            ticket: self.ticket,
            session: self.session,
            generation: self.generation,
            owner: self.owner,
            kind: Kind::OneShot,
        }
    }
}

/// Development counts of a served collection's work (W10): body bytes and number lexemes
/// the decoder read, body bytes read again to name a refused reply's failure (at most the
/// body, once, and only for a refused reply), rows converted, and replaces released with
/// their rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServedCounts {
    pub requests: usize,
    pub bytes: u64,
    pub numbers: u64,
    pub reread: u64,
    pub converted: usize,
    pub replaces: usize,
    pub replaced_rows: usize,
}

pub(super) type DecodeMapped =
    fn(&Served, &[u8]) -> (Result<Option<Value>, PortRefusal>, exact_core_fetch::Counts);
pub(super) type ConvertRows =
    for<'a> fn(&source::Plan, Decoded<'a>) -> Result<Vec<Row>, source::Refusal>;

/// The served collection's source, its rows' converter and the outstanding request.
pub(crate) struct Served {
    /// The collection's name, for the journal and refusals.
    name: String,
    /// The source's name, its `fetches` row, the list type it is declared to answer and
    /// the relaxed list type its reply is read as (each required field an option, so a
    /// row that lacks one reaches the converter, which names the row and the field).
    source: String,
    row: FetchesId,
    ty: TypesId,
    relaxed: TypesId,
    /// The plan the reply is decoded with: the app's, with the relaxed rows added. It is
    /// kept beside the running plan, whose bytes stay what a recompile gives.
    decoding: Plan,
    key: usize,
    second_key: Option<usize>,
    /// Per-field RFC 6901 JSON Pointers, empty when all fields use their declared names.
    field_pointers: Vec<String>,
    decode_mapped: Option<DecodeMapped>,
    /// The row shape's field names, by place, to name a refused field.
    fields: Vec<String>,
    pub(super) convert: source::Plan,
    convert_ranked: Option<ConvertRows>,
    /// The request, formed at admission and sent once, when the app opens.
    request: Option<exact_runner::Request>,
    /// Its work, until the carrier takes it.
    work: Option<Work<SourceCapability>>,
    /// The request's ticket and where it stands, once asked.
    asked: Option<(Ticket, Asked)>,
    /// The ticket cancelled at close, for the carrier to stop carrying.
    cancelled: Vec<Ticket>,
    /// Rows a reply converted, until they are released as one replace.
    rows: Option<Vec<Row>>,
    /// Replaces released and not yet answered: counted where they are minted and spent.
    out: usize,
    pub(super) counts: ServedCounts,
    #[cfg(test)]
    pub(crate) seed: Seed,
}

/// Where the one request stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Out,
    Answered,
    Cancelled,
}

/// Seeded excess work and faults the served checks refuse (tests only).
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Seed {
    #[default]
    None,
    /// The converter runs twice over the reply.
    ConvertTwice,
    /// The adapter yields a row's last two fields in each other's place.
    FieldsReordered,
    /// Each row is released as a replace of its own.
    ReplacePerRow,
    /// A refused reply's page is staged before the converter finished: an empty replace.
    StagedBeforeConvert,
    /// Rows convert individually instead of as one reply, skipping composite-key checks.
    SkipDuplicateCompositeKey,
}

impl Served {
    /// The source of `plan`'s served declaration, admitted: called with no arguments and
    /// naming no kept secret, which this slice does not send (refused by name), with the
    /// converter for the collection `parts` declare.
    pub(crate) fn new(
        plan: &CollectionPlan,
        parts: &catalog::Parts,
        shape: u32,
        links: CollectionLinks,
    ) -> Result<Self, String> {
        let (inner, declaration) = (plan.plan(), plan.declaration());
        let name = declaration.name.clone();
        let served_part = declaration
            .served
            .as_ref()
            .ok_or_else(|| format!("collection {name:?} is not served"))?;
        let row = served_part.source;
        let fetch = inner.fetches.get(row.0 as usize).ok_or_else(|| {
            format!("collection {name:?}: its source's request is not in the plan")
        })?;
        let declared = &inner.sources[fetch.source.0 as usize];
        let source = inner.str(declared.name).to_owned();
        let rows = inner.type_(declared.ty);
        if rows.kind != TypeKind::List || rows.elem != Some(declaration.shape) {
            return Err(format!(
                "collection {name:?} is served by `{source}`, which does not answer a list of \
                 the collection's rows; serve it from a source declared `as shape {}[]`",
                inner.str(inner.type_(declaration.shape).name)
            ));
        }
        let request = exact_runner::runner::request_of(inner, fetch, &source, &[], |_| None)
            .map_err(|why| {
                format!(
                    "collection {name:?} is served by `{source}`, whose request cannot be sent: \
                     {why:?}; a served collection's source names no kept secret in this slice"
                )
            })?;
        let convert = parts
            .with_collection(shape, |collection| match links.ranked {
                Some(ranked) => (ranked.prepare)(
                    &collection,
                    parts.served_position.expect("checked served order"),
                ),
                None => source::Plan::new(&collection),
            })
            .map_err(|why| format!("collection {name:?}: its rows cannot be served: {why:?}"))?;
        let fields = (inner.type_(declaration.shape).fields.iter())
            .map(|id| inner.str(inner.field(id).name).to_owned())
            .collect();
        let mut decoding = inner.clone();
        let relaxed = relaxed_rows(&mut decoding, declaration.shape, declared.ty);
        let start = inner.type_(declaration.shape).fields.start;
        let key = (declaration.key.0 - start) as usize;
        let second_key = served_part.second_key.map(|id| (id.0 - start) as usize);
        let field_pointers = served_part.field_pointers.clone();
        Ok(Self {
            name,
            source,
            row,
            ty: declared.ty,
            relaxed,
            decoding,
            key,
            second_key,
            field_pointers,
            decode_mapped: links.decode_mapped,
            fields,
            convert,
            convert_ranked: links.ranked.map(|ranked| ranked.convert),
            request: Some(request),
            work: None,
            asked: None,
            cancelled: Vec::new(),
            rows: None,
            out: 0,
            counts: ServedCounts::default(),
            #[cfg(test)]
            seed: Seed::None,
        })
    }

    /// The request, once: its work under `capability`, and the journal's line for it in
    /// the form the runner writes for a request it enqueues.
    fn ask(&mut self, capability: SourceCapability) -> Option<(Work<SourceCapability>, String)> {
        let request = self.request.take()?;
        let ticket = capability.ticket;
        self.asked = Some((ticket, Asked::Out));
        self.counts.requests += 1;
        let line = format!(
            "request {ticket} ({}): {} {}",
            self.name, request.method, request.url
        );
        let work = Work {
            capability,
            target: self.name.clone(),
            method: request.method,
            url: request.url,
            headers: request.headers,
            body: request.body,
            forced: false,
        };
        Some((work, line))
    }

    pub(super) fn decode_mapped(
        &self,
        body: &[u8],
    ) -> (Result<Option<Value>, PortRefusal>, exact_core_fetch::Counts) {
        let plan = &self.decoding;
        let fetch = &plan.fetches[self.row.0 as usize];
        let (value, counts) =
            exact_core_fetch::decode_bound_mapped(plan, fetch, self.ty, &self.field_pointers, body);
        let value = value.transpose().map_err(|why| {
            let at = match why.slot {
                Some(slot) => {
                    let path = self.mapped_path(slot).unwrap_or_default();
                    format!(
                        "row {} field `{}` at `{path}`",
                        why.row + 1,
                        self.fields[slot]
                    )
                }
                None => format!("row {}", why.row + 1),
            };
            let message = format!(
                "{}: {at} expected {}, got {}",
                self.source, why.expected, why.actual
            );
            refusal("shape", &message, "FieldKind")
        });
        (value, counts)
    }

    /// The rows of `reply` or their refusal. A mapped field mismatch has its own details.
    /// Other refusals use the ordinary declared source's code, message and reason.
    /// The store applies the collection's declared order when it writes the rows.
    fn rows(&mut self, reply: Reply) -> Result<Vec<Row>, PortRefusal> {
        let refused = |why: exact_runner::DataError| match why {
            exact_runner::DataError::Failed(code, message, reason) => {
                refusal(code.name(), &message, &reason)
            }
            other => refusal(FailureCode::Error.name(), &format!("{other:?}"), ""),
        };
        let outcome = http(reply).map_err(|why| refusal(FailureCode::Error.name(), &why, ""))?;
        let plan = &self.decoding;
        let fetch = &plan.fetches[self.row.0 as usize];
        let ordinary = |outcome| {
            let decoded =
                exact_runner::runner::decode_reply_of(plan, fetch, self.ty, &self.source, outcome);
            decoded.map_or_else(refused, |_| {
                let message = format!("{}: the reply is outside the declared shape", self.source);
                refusal(FailureCode::Shape.name(), &message, "")
            })
        };
        let response = match outcome {
            Outcome::Response(response) if (200..300).contains(&response.status) => response,
            outcome => return Err(ordinary(outcome)),
        };
        let value = match self.decode_mapped {
            Some(decode) => {
                let (value, counts) = decode(self, &response.body);
                self.counts.bytes += counts.bytes;
                self.counts.numbers += counts.numbers;
                value?
            }
            None => {
                let (value, counts) =
                    exact_core_fetch::decode_bound(plan, fetch, self.relaxed, &response.body);
                self.counts.bytes += counts.bytes;
                self.counts.numbers += counts.numbers;
                value
            }
        };
        let Some(value) = value else {
            // The bound decoder names no failure: the ordinary road reads the body once more
            // to give its code, message and reason. Only a refused reply pays this pass.
            self.counts.reread += response.body.len() as u64;
            return Err(ordinary(Outcome::Response(response)));
        };
        #[cfg(test)]
        if self.seed == Seed::ConvertTwice {
            let _ = self.convert.convert(Decoded(&value, self.seed));
            self.counts.converted += list_len(&value);
        }
        #[cfg(test)]
        let decoded = Decoded(&value, self.seed);
        #[cfg(not(test))]
        let decoded = Decoded(&value);
        #[cfg(test)]
        if self.seed == Seed::StagedBeforeConvert {
            self.rows = Some(Vec::new());
        }
        #[cfg(test)]
        if self.seed == Seed::SkipDuplicateCompositeKey {
            return self.convert_each_row(&value);
        }
        let rows = match self.convert_ranked {
            Some(convert) => convert(&self.convert, decoded),
            None => self.convert.convert_flat(decoded),
        }
        .map_err(|why| self.convert_refusal(why))?;
        // The view reads a number key as a number, which holds an integer exactly only to
        // a magnitude of 2^53 - 1: a larger key would show, and order, as another.
        let inexact = |row: &Row, slot: usize| match row.fields.get(slot) {
            Some(records::Value::Signed(n)) => n.unsigned_abs() > EXACT_INTEGER,
            _ => false,
        };
        let invalid = match self.second_key {
            None => (rows.iter().position(|row| inexact(row, self.key))).map(|at| (at, self.key)),
            Some(second) => rows.iter().enumerate().find_map(|(at, row)| {
                let slot = [self.key, second]
                    .into_iter()
                    .find(|&slot| inexact(row, slot));
                slot.map(|slot| (at, slot))
            }),
        };
        if let Some((at, slot)) = invalid {
            return Err(self.convert_refusal(source::Refusal {
                row: Some(at),
                field: Some(slot as u32 + 1),
                kind: ConvertKind::InexactNumber,
            }));
        }
        self.counts.converted += rows.len();
        Ok(rows)
    }

    /// The JSON Pointer a collection with mapped fields reads field `slot` at: its declared
    /// path, or its name's member. None for a collection that maps no field.
    fn mapped_path(&self, slot: usize) -> Option<String> {
        let path = self.field_pointers.get(slot)?;
        Some(match path.is_empty() {
            true => format!("/{}", self.fields[slot]),
            false => path.clone(),
        })
    }

    /// A converter's refusal as `failure(x)` reads it: the row by its place from one and
    /// the field by name. A number out of range in a collection with mapped fields names
    /// the path it was read at and the kinds, as the mapped decoder's refusal does.
    pub(super) fn convert_refusal(&self, why: source::Refusal) -> PortRefusal {
        let slot = why.field.and_then(|number| number.checked_sub(1));
        let field = slot.and_then(|slot| self.fields.get(slot as usize));
        let mapped = slot.and_then(|slot| self.mapped_path(slot as usize));
        if let (Some(row), Some(field), Some(path), ConvertKind::InexactNumber) =
            (why.row, field, mapped, why.kind)
        {
            let message = format!(
                "{}: row {} field `{field}` at `{path}` expected a number of magnitude at most \
                 2^53 - 1, got a larger number",
                self.source,
                row + 1
            );
            return refusal(FailureCode::Shape.name(), &message, "InexactNumber");
        }
        let at = match (why.row, field) {
            (Some(row), Some(field)) => format!("row {} field `{field}`", row + 1),
            (Some(row), None) => format!("row {}", row + 1),
            (None, _) => "the reply".to_owned(),
        };
        let what = match why.kind {
            ConvertKind::Case => "is missing or not of its declared type",
            ConvertKind::InexactNumber => "is not a number its field holds exactly",
            ConvertKind::RepeatedKey => "repeats a key an earlier row holds",
            ConvertKind::ProjectionTooWide => "is too long to order the collection by",
        };
        // A field missing or of another type is the ordinary road's shape failure, which
        // carries no reason; the others have no ordinary twin and are named.
        let reason = match why.kind {
            ConvertKind::Case => String::new(),
            kind => format!("{kind:?}"),
        };
        let message = format!("{}: {at} {what}", self.source);
        refusal(FailureCode::Shape.name(), &message, &reason)
    }

    /// The replaces to release: one of every row a reply converted.
    fn take_rows(&mut self) -> Vec<Vec<Row>> {
        let Some(rows) = self.rows.take() else {
            return Vec::new();
        };
        #[cfg(test)]
        if self.seed == Seed::ReplacePerRow {
            self.counts.replaces += rows.len();
            self.counts.replaced_rows += rows.len();
            return rows.into_iter().map(|row| vec![row]).collect();
        }
        self.counts.replaces += 1;
        self.counts.replaced_rows += rows.len();
        vec![rows]
    }
}

/// The largest integer magnitude a number holds exactly: 2^53 - 1.
const EXACT_INTEGER: u64 = (1 << 53) - 1;

/// Whether a stored row holds a number key past [`EXACT_INTEGER`].
pub(crate) fn inexact(presented: &records::Presented) -> bool {
    (presented.row.fields.iter())
        .any(|field| matches!(field, records::Value::Signed(n) if n.unsigned_abs() > EXACT_INTEGER))
}

#[cfg(test)]
fn list_len(value: &Value) -> usize {
    match value {
        Value::List(items) => items.len(),
        _ => 0,
    }
}

/// A decoded reply as the converter views it: a list of records whose fields are in the
/// shape's declared order (the order `decode_bound` builds them in, whatever order the
/// reply's members have), each number the text of its lexeme.
#[derive(Clone, Copy)]
pub(super) struct Decoded<'a>(pub(super) &'a Value, #[cfg(test)] pub(super) Seed);

impl<'a> View<'a> for Decoded<'a> {
    fn list(self) -> Option<impl Iterator<Item = Self>> {
        match self.0 {
            Value::List(items) => Some(items.iter().map(move |item| self.with(item))),
            _ => None,
        }
    }

    fn record(self) -> Option<impl Iterator<Item = Self>> {
        let Value::Record(fields) = self.0 else {
            return None;
        };
        let (n, reordered) = (fields.len(), self.reordered());
        let place = move |i: usize| match reordered && n >= 2 && i + 2 >= n {
            true => 2 * n - 3 - i,
            false => i,
        };
        Some((0..n).map(move |i| self.with(&fields[place(i)])))
    }

    fn option(self) -> Option<Option<Self>> {
        match self.0 {
            Value::Option(inner) => Some(inner.as_deref().map(|inner| self.with(inner))),
            _ => None,
        }
    }

    /// A required field arrives as an option of the relaxed row: absent is no text.
    fn text(self) -> Option<&'a str> {
        self.required()?.as_str()
    }

    fn boolean(self) -> Option<bool> {
        match self.required()? {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

impl<'a> Decoded<'a> {
    /// A required field's value: the relaxed row holds it as an option, none when absent.
    fn required(self) -> Option<&'a Value> {
        match self.0 {
            Value::Option(inner) => inner.as_deref(),
            value => Some(value),
        }
    }

    /// Whether the seed reorders a record's fields; never outside tests.
    fn reordered(self) -> bool {
        #[cfg(test)]
        return self.1 == Seed::FieldsReordered;
        #[cfg(not(test))]
        false
    }

    fn with(self, value: &'a Value) -> Self {
        Decoded(
            value,
            #[cfg(test)]
            self.1,
        )
    }
}

impl Collecting {
    /// Development counts of the served collection's work.
    pub fn served_counts(&self) -> Option<ServedCounts> {
        self.served.as_ref().map(|served| served.counts)
    }

    /// Ask the served collection's source, once, when the app opens: its work joins what
    /// the carrier takes, and the runner's journal records the request.
    pub(crate) fn ask_served(&mut self) {
        let ticket = self.door.next;
        let Some(served) = self.served.as_mut() else {
            return;
        };
        // Wrapping would take 2^64 issued operations.
        self.door.next += 1;
        let (info, stamp) = self.door.epoch.issue_for_owner(self.session, ticket, OWNER);
        let capability = SourceCapability {
            ticket,
            session: info.session,
            generation: info.generation,
            owner: info.owner,
            stamp,
        };
        let Some((work, line)) = served.ask(capability) else {
            return;
        };
        served.work = Some(work);
        if let Some(runner) = self.engine.selected_runner() {
            runner.log(line);
        }
    }

    /// Close the served collection: its outstanding request is cancelled, so its reply
    /// changes nothing.
    pub fn close_served(&mut self) {
        if let Some(served) = self.served.as_mut() {
            if let Some((ticket, asked @ Asked::Out)) = served.asked.as_mut() {
                *asked = Asked::Cancelled;
                served.cancelled.push(*ticket);
            }
        }
        if let Some(served) = self.served.as_mut() {
            served.work = None;
        }
    }

    /// Served replies whose rows the writer has not answered: released and unanswered, or
    /// converted and not yet released. Not edits, so not part of [`Collecting::unsaved`].
    /// An origin collection reads one pointer.
    pub fn unstored_replies(&self) -> usize {
        (self.served.as_ref()).map_or(0, |s| s.out + usize::from(s.rows.is_some()))
    }

    /// A replace's capability was spent by its answer.
    pub(crate) fn replace_answered(&mut self) {
        if let Some(served) = self.served.as_mut() {
            served.out -= 1;
        }
    }

    /// The served request's work, once, for the carrier.
    pub(crate) fn take_source_work(&mut self) -> Option<Work<SourceCapability>> {
        self.served.as_mut()?.work.take()
    }

    pub(crate) fn take_served_cancelled(&mut self) -> Vec<Ticket> {
        (self.served.as_mut()).map_or_else(Vec::new, |served| std::mem::take(&mut served.cancelled))
    }

    /// The replaces a reply's rows release, each with a capability of its own.
    pub(crate) fn take_replaces(&mut self) -> Vec<CollectionWork<CollectionCapability>> {
        let batches = (self.served.as_mut()).map_or_else(Vec::new, |served| {
            let batches = served.take_rows();
            served.out += batches.len();
            batches
        });
        let mut out = Vec::with_capacity(batches.len());
        for rows in batches {
            let capability = self.mint(CollectionKind::Replace, None, 0);
            out.push(CollectionWork {
                capability,
                op: CollectionOp::Replace { rows },
            });
        }
        out
    }

    /// Whether a reply to the served request may be delivered under `capability`, checked
    /// as the door checks one (the session, the construction, the ticket outstanding),
    /// before a recording host saves the reply.
    pub(crate) fn admit_served(&self, capability: &SourceCapability) -> Result<(), Verdict> {
        if capability.session != self.session {
            return Err(Verdict::WrongSession);
        }
        let construction = Construction {
            session: capability.session,
            generation: capability.generation,
            stamp: capability.stamp,
        };
        (self.door.epoch).check_construction(self.session, &construction, |_| true)?;
        let (Some(served), Some(_)) = (self.served.as_ref(), self.engine.selected_runner_ref())
        else {
            return Err(Verdict::UnknownCapability);
        };
        match served.asked {
            Some((ticket, Asked::Out)) if ticket == capability.ticket => Ok(()),
            Some((ticket, Asked::Answered)) if ticket == capability.ticket => {
                Err(Verdict::Consumed)
            }
            Some((ticket, Asked::Cancelled)) if ticket == capability.ticket => {
                Err(Verdict::Cancelled)
            }
            _ => Err(Verdict::UnknownCapability),
        }
    }

    /// The served request's reply, admitted by [`Collecting::admit_served`]. It spends the
    /// ticket and is a turn of that ticket, so a recording session journals the reply with
    /// it: rows a reply converted wait to be released as one replace, and the turn writes
    /// nothing; a refused reply is told to the runner's origin state as its failure,
    /// keeping the rows. A call's or a durable answer to the HTTP request is refused as the
    /// ordinary engine refuses one, `ReplyRefused`, and fails the request. A reply after
    /// close is cancelled and changes nothing.
    pub(crate) fn deliver_served(
        &mut self,
        capability: &SourceCapability,
        reply: Reply,
    ) -> Verdict {
        if let Err(verdict) = self.admit_served(capability) {
            return verdict;
        }
        let served = self.served.as_mut().expect("admitted");
        served.asked = Some((capability.ticket, Asked::Answered));
        let http = matches!(reply, Reply::Response { .. } | Reply::Failed { .. });
        let answer = match http {
            false => {
                let message = format!("{}: an answer that is not an HTTP reply", served.source);
                OriginAnswer::Served(Err(refusal(FailureCode::Error.name(), &message, "")))
            }
            true => match served.rows(reply) {
                Ok(rows) => {
                    served.rows = Some(rows);
                    OriginAnswer::Sourced
                }
                Err(why) => OriginAnswer::Served(Err(why)),
            },
        };
        if let Some(runner) = self.engine.selected_runner() {
            runner.data().owed_by = capability.ticket;
        }
        let verdict = (self.engine)
            .selected_delivery(capability.ticket, |runner| runner.origin_answer(answer));
        match http {
            true => verdict,
            false => Verdict::ReplyRefused,
        }
    }
}

/// The relaxed list of `shape`'s rows, added to `plan`: a record of the same field names in
/// which each required field is an option of its type, in a list with the maximum of the
/// source's declared list `rows`. The decoder reads a reply into it with the same rules, so
/// a row that lacks a required field decodes with that field absent, and the converter
/// refuses it by its row and field, and a reply longer than the maximum is refused.
pub(crate) fn relaxed_rows(plan: &mut Plan, shape: TypesId, rows: TypesId) -> TypesId {
    let push = |plan: &mut Plan, row: TypesRow| {
        plan.types.push(row);
        TypesId(plan.types.len() as u32 - 1)
    };
    let declared = plan.type_(shape).clone();
    let start = plan.fields.len() as u32;
    for id in declared.fields.iter() {
        let field = plan.field(id).clone();
        let ty = match plan.type_(field.ty).kind {
            TypeKind::Option => field.ty,
            _ => {
                let option = plan
                    .types
                    .iter()
                    .position(|t| t.kind == TypeKind::Option && t.elem == Some(field.ty));
                match option {
                    Some(at) => TypesId(at as u32),
                    None => {
                        let name = plan.type_(field.ty).name;
                        let row = TypesRow {
                            kind: TypeKind::Option,
                            elem: Some(field.ty),
                            fields: FieldsRange::default(),
                            name,
                        };
                        push(plan, row)
                    }
                }
            }
        };
        plan.fields.push(FieldsRow {
            name: field.name,
            ty,
        });
    }
    let fields = FieldsRange {
        start,
        len: declared.fields.len,
    };
    let record = TypesRow {
        fields,
        ..declared.clone()
    };
    let record = push(plan, record);
    let list = TypesRow {
        kind: TypeKind::List,
        elem: Some(record),
        fields: FieldsRange::default(),
        name: declared.name,
    };
    let maximum = plan.list_maximum(rows);
    let list = push(plan, list);
    if maximum.is_some() || !plan.list_maxima.is_empty() {
        let none = exact_plan::ListMaximaRow { maximum: 0 };
        plan.list_maxima.resize(plan.types.len(), none);
        plan.list_maxima[list.0 as usize].maximum = maximum.map_or(0, |m| m.get());
    }
    list
}
