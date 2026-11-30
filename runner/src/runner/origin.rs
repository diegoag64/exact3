//! The selected origin collection's entries into the ordinary turn (LLP 1172.026.006 §4, §8).
//!
//! A source selects the collection by returning [`OriginHooks`] from
//! [`DataSource::origin_hooks`]. Every function here is generic over that source or
//! `#[inline]`, so a product whose source returns `None` compiles none of it. Keep it so,
//! and derive no `Debug` a check does not read: a non-generic function compiled in this
//! crate gives shared drop glue another caller, which changes an ordinary inlining decision
//! before link-time optimisation drops the function.
//!
//! The ordinary runner reaches this module at one point only, an `#[inline(always)]` call
//! that matches `D::origin_hooks()` and so folds away for an ordinary source:
//! `Runner::run_action_inner` evaluates an action body through [`Runner::eval_action`].
//! The fed region and the status slots need no hook: the selected engine gives its plan
//! one root slot that holds the presented window and points the declared repeat at it, and
//! status projections are ordinary slot writes. When changing that call site, keep
//! `commit.rs`'s line count: a release links its panic locations.
//!
//! The runner stages; the selected engine decides, at the public turn's boundary. An
//! action's reached markers are captured in execution order against the pre-turn
//! snapshot; their arguments run with the action's parameters and a copy of its locals.
//! Admission is prepared in the action (status writes join its outcome). Each runner
//! commit's conclusion keeps its points for the public turn or drops them with the commit
//! ([`OriginState::concluded`], reached through the source's `keep_sent`). When the public
//! turn's record is written, the engine calls [`Runner::origin_turn_ended`]: an accepted
//! turn releases one edit holding every point its commits kept, in execution order (at
//! most [`MAX_POINTS`] over the public turn); any other verdict discards them, their draws
//! still recorded.
//!
//! An answer is a port fact: the head, the outstanding edit and the phase follow it once
//! the door admits it. Its projection into the slots and the window is owed until a turn
//! that carries it stands: the answer's own turn, or a public turn of its own
//! ([`Runner::origin_publish`]) once the next public entry that recorded an accepted turn
//! has returned. A refused publication is not attempted again until something new is owed
//! or an accepted turn writes a slot. A quiet frame publishes nothing.
use super::*;
use crate::vm::{Env, Outcome, Trap};
use exact_plan::collection::{Declaration, Operation};
use exact_plan::{SlotsId, TypeKind};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

type ActionEntry<D> = fn(&Runner<D>, ActionsId, &[u8], &Env<'_>, &[u32]) -> Result<Outcome, Trap>;

/// The entries a source with an origin collection selects through
/// [`DataSource::origin_hooks`]. Each is reached only from that source's runner.
#[doc(hidden)]
pub struct OriginHooks<D: DataSource> {
    /// Evaluate an action body, capturing its write points against the pre-turn snapshot.
    pub(crate) action: ActionEntry<D>,
    state: fn(&D) -> Option<&OriginState>,
    state_mut: fn(&mut D) -> Option<&mut OriginState>,
}

impl<D: DataSource> OriginHooks<D> {
    /// The runner's entries over the source's collection state, once installed.
    #[inline]
    pub fn new(
        state: fn(&D) -> Option<&OriginState>,
        state_mut: fn(&mut D) -> Option<&mut OriginState>,
    ) -> Self {
        Self {
            action: Runner::<D>::capture,
            state,
            state_mut,
        }
    }
}

/// The settled origin head, in the runner's own terms (LLP 1172.026.006 §3).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct Head {
    pub seq: u64,
    pub last_op: Option<Op>,
}

/// An operation identity: the writer epoch and a checked counter (§4).
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct Op {
    pub epoch: u64,
    pub counter: u64,
}

/// One field of a captured row, of the kind its declaration names.
#[derive(Clone, PartialEq)]
#[allow(missing_docs)]
pub enum Field {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// One captured point, in execution order, checked against the row's declared fields.
/// An `Add` row already holds its made key.
#[derive(Clone, PartialEq)]
#[allow(missing_docs)]
pub enum Point {
    Add(Vec<Field>),
    Put(Vec<Field>),
    Remove(String),
}

/// The most points one turn admits as one edit (§4).
pub const MAX_POINTS: usize = 8;

/// What the runner asks of the origin port, in issue order.
#[derive(Clone, PartialEq)]
#[allow(missing_docs)]
pub enum OriginWork {
    Open,
    Edit {
        op: Op,
        expected: Head,
        points: Vec<Point>,
    },
    /// Read from the start, forward, up to `limit` rows at the settled head. `read` names
    /// this demand; a newer one supersedes it.
    Read {
        read: u64,
        limit: usize,
    },
}

/// A port refusal or remedy as the app reads it: `failure(x)`'s code, message and reason.
#[derive(Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct PortRefusal {
    pub code: &'static str,
    pub message: String,
    pub reason: String,
}

/// A port answer, delivered through the selected door as its own turn.
#[derive(Clone, PartialEq)]
#[allow(missing_docs)]
pub enum OriginAnswer {
    Opened(Result<Head, PortRefusal>),
    Committed {
        op: Op,
        head: Head,
    },
    Refused {
        op: Op,
        why: PortRefusal,
    },
    Reconcile {
        op: Op,
    },
    /// The answer to read `read`: rows in ascending key order at `head`.
    Window {
        read: u64,
        rows: Result<(Head, Vec<Value>), PortRefusal>,
    },
}

/// Where the 16-byte draws for made keys come from (LLP 1172.026.006 §3).
#[allow(missing_docs)]
pub enum Draws {
    /// A live source, consumed once per reached `add`.
    Live(Box<dyn FnMut() -> [u8; 16]>),
    /// A recorded session's draws, consumed in the order they were recorded.
    Replay(VecDeque<RecordedDraw>),
}

/// One consumed draw: the evaluation that consumed it, the placement, and its bytes.
#[derive(Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct RecordedDraw {
    pub turn: u64,
    pub site: u32,
    pub bytes: Vec<u8>,
}

/// Why a replayed session's draws do not fit what it reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum DrawRefusal {
    /// A reached `add` has no recorded draw for its turn.
    Missing { turn: u64, site: u32 },
    /// A recorded draw for this turn was not consumed.
    Extra { turn: u64, site: u32 },
    /// A recorded draw is not 16 bytes.
    Truncated { turn: u64, site: u32, len: usize },
    /// The next recorded draw belongs to another placement.
    Order { turn: u64, site: u32, recorded: u32 },
}

impl DrawRefusal {
    #[inline]
    fn trap(self, pc: usize) -> Trap {
        let capability = match self {
            Self::Missing { .. } => "a recorded draw for this add: replay the whole session",
            Self::Extra { .. } => "no further recorded draw in this turn: replay the whole session",
            Self::Truncated { .. } => "a 16-byte recorded draw: record draws, not a launch seed",
            Self::Order { .. } => "the recorded draw order: replay draws as recorded",
        };
        Trap::MissingCapability { pc, capability }
    }
}

/// Development counts of the collection's work, read by the cost law's check.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct OriginCounts {
    pub edits: usize,
    pub head_uses: usize,
    pub reads: usize,
    pub read_rows: usize,
    pub entering: usize,
    pub changed: usize,
    pub leaving: usize,
    pub captures: usize,
    /// Rows the projection visited, counted at each visit (each presented and each
    /// incoming row once).
    pub projected: usize,
    /// Commits that published owed projections, accepted or refused.
    pub publications: usize,
}

/// Where the collection stands with its port.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The open is outstanding.
    Opening,
    /// The first window's read is outstanding.
    Reading,
    /// Writes are admitted, one edit at a time.
    Open,
    /// The open or a window was refused; writes are refused at admission.
    Failed,
    /// The port could not say whether the outstanding edit applied. Final in this slice:
    /// the collection has failed by name (`collection-recovery`), the edit stays pending
    /// (only reconciliation settles it, LLP 1172.026.006 §6, a later slice), and every
    /// later answer, for that operation or any other, is refused before it is spent and
    /// changes nothing.
    Reconciling,
}

/// A named write reached in a turn: its pending and result slots, and their values when
/// the turn began, which a discarded edit restores.
struct Named {
    pending: SlotsId,
    result: SlotsId,
    before: (Value, Value),
}

/// Points staged by one commit, or kept by a public turn's commits that stood.
#[derive(Default)]
struct Staged {
    points: Vec<Point>,
    named: Vec<Named>,
    admit: bool,
    journal: Option<String>,
}

impl Staged {
    #[inline]
    fn join(&mut self, later: Staged) {
        if self.points.is_empty() && self.named.is_empty() {
            self.admit = later.admit;
        }
        self.points.extend(later.points);
        for named in later.named {
            if !self.named.iter().any(|n| n.result == named.result) {
                self.named.push(named);
            }
        }
        self.journal = self.journal.take().or(later.journal);
    }
}

/// The outstanding edit, with each named write's pending and result slots and the attempt
/// that admitted it.
struct Outstanding {
    op: Op,
    named: Vec<(SlotsId, SlotsId, u64)>,
}

/// Per-turn state the capture writes through a shared borrow of the runner.
struct Capture {
    evaluations: u64,
    /// What the commit in progress staged.
    staged: Staged,
    /// What the public turn's commits that stood kept.
    kept: Staged,
    draws: Draws,
    record: Vec<RecordedDraw>,
    refusal: Option<DrawRefusal>,
}

/// The collection's state, held by the selecting source.
pub struct OriginState {
    declaration: Declaration,
    window: SlotsId,
    markers: BTreeMap<u32, (Vec<u32>, Vec<usize>)>,
    key_index: usize,
    limit: usize,
    phase: Phase,
    head: Option<Head>,
    epoch: u64,
    counter: u64,
    outstanding: Option<Outstanding>,
    work: Vec<OriginWork>,
    capture: RefCell<Capture>,
    first_window: bool,
    counts: std::cell::Cell<OriginCounts>,
    /// Projections the port settled that no standing turn has published yet.
    owed: Vec<(SlotsId, Value)>,
    /// Publishing what is owed presents the first window.
    owed_opens: bool,
    /// The latest attempt of each named write, by its result slot.
    attempts: BTreeMap<u32, u64>,
    /// The live read and its limit; at most one read is live.
    reading: Option<(u64, usize)>,
    /// Reads demanded so far.
    reads: u64,
    /// A publication of what is owed was refused, and no turn since owed anything new or
    /// wrote a slot: the same refusal is certain, so none is attempted.
    refused_publication: bool,
    /// A window ahead of the settled head was cancelled: the outstanding edit's answer
    /// reads again.
    reread: bool,
}

/// The most rows one window holds (LLP 1172.026.006 §5).
pub const MAX_WINDOW: usize = 256;
/// The lead read beyond the viewport's rows (§5).
pub const WINDOW_LEAD: usize = 128;

impl OriginState {
    /// State for `declaration`, whose rows the plan's `window` slot presents. `key_index`
    /// is the key's position among the row's fields; `viewport` bounds the list's height.
    #[inline]
    pub fn new(
        declaration: Declaration,
        window: SlotsId,
        key_index: usize,
        viewport: f64,
        epoch: u64,
        draws: Draws,
    ) -> Self {
        let mut markers: BTreeMap<u32, (Vec<u32>, Vec<usize>)> = BTreeMap::new();
        for (index, site) in declaration.sites.iter().enumerate() {
            let entry = markers.entry(site.action.0).or_default();
            entry.0.push(site.statement_offset);
            entry.1.push(index);
        }
        let mut state = Self {
            declaration,
            window,
            markers,
            key_index,
            limit: 0,
            phase: Phase::Opening,
            head: None,
            epoch,
            counter: 0,
            outstanding: None,
            work: vec![OriginWork::Open],
            capture: RefCell::new(Capture {
                evaluations: 0,
                staged: Staged::default(),
                kept: Staged::default(),
                draws,
                record: Vec::new(),
                refusal: None,
            }),
            first_window: true,
            counts: Default::default(),
            owed: Vec::new(),
            owed_opens: false,
            attempts: BTreeMap::new(),
            reading: None,
            reads: 0,
            refused_publication: false,
            reread: false,
        };
        state.set_viewport(viewport);
        state
    }

    /// The first window's limit: the viewport's rows at the declared pitch and the lead,
    /// at most [`MAX_WINDOW`].
    #[inline]
    pub fn set_viewport(&mut self, height: f64) {
        let rows = (height.max(0.0) / self.declaration.pitch).ceil() as usize;
        self.limit = rows.saturating_add(WINDOW_LEAD).min(MAX_WINDOW);
    }

    /// The window limit in force.
    #[inline]
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Released work, in issue order.
    #[inline]
    pub fn take_work(&mut self) -> Vec<OriginWork> {
        std::mem::take(&mut self.work)
    }

    /// Every draw consumed so far, with its turn and placement.
    #[inline]
    pub fn draws(&self) -> Vec<RecordedDraw> {
        self.capture.borrow().record.clone()
    }

    /// The replay refusal that stopped a turn, if one did.
    #[inline]
    pub fn draw_refusal(&self) -> Option<DrawRefusal> {
        self.capture.borrow().refusal
    }

    /// A replay that ends with recorded draws left over refuses by name.
    #[inline]
    pub fn finish_replay(&self) -> Result<(), DrawRefusal> {
        match &self.capture.borrow().draws {
            Draws::Replay(left) => match left.front() {
                Some(draw) => Err(DrawRefusal::Extra {
                    turn: draw.turn,
                    site: draw.site,
                }),
                None => Ok(()),
            },
            Draws::Live(_) => Ok(()),
        }
    }

    /// The settled head.
    #[inline]
    pub fn head(&self) -> Option<Head> {
        self.head
    }

    /// The declaration this state serves.
    #[inline]
    pub fn declaration(&self) -> &Declaration {
        &self.declaration
    }

    /// Development counts since construction.
    #[inline]
    pub fn counts(&self) -> OriginCounts {
        self.counts.get()
    }

    #[inline]
    fn count(&self, f: impl FnOnce(&mut OriginCounts)) {
        let mut counts = self.counts.get();
        f(&mut counts);
        self.counts.set(counts);
    }

    /// Whether read `read` was demanded and a newer demand superseded it. Its answer
    /// changes nothing and fails nothing.
    #[inline]
    pub fn superseded(&self, read: u64) -> bool {
        read <= self.reads && self.reading.map(|(live, _)| live) != Some(read)
    }

    /// Whether `answer` answers the work outstanding, checked before the door spends its
    /// capability: an open's head names an operation exactly when its sequence is past
    /// zero; an edit's answer names the outstanding operation and a commit's head follows
    /// the settled head; a window answers the live read, at the settled head, with at most
    /// the rows it asked for in strictly ascending key order. After a reconciliation every
    /// answer is refused.
    #[inline]
    pub fn fits(&self, answer: &OriginAnswer) -> Result<(), &'static str> {
        if self.phase == Phase::Reconciling {
            return Err("the collection needs reconciliation: reopen it");
        }
        let outstanding = self.outstanding.as_ref().map(|o| o.op);
        let ascending = |rows: &[Value]| {
            let keys: Option<Vec<&str>> = rows.iter().map(|row| self.key_of(row)).collect();
            keys.is_some_and(|keys| keys.windows(2).all(|pair| pair[0] < pair[1]))
        };
        let limit = self.reading.map_or(0, |(_, limit)| limit);
        match answer {
            OriginAnswer::Opened(_) if self.phase != Phase::Opening => {
                Err("the collection is already open")
            }
            OriginAnswer::Opened(Ok(head)) if (head.seq == 0) != head.last_op.is_none() => {
                Err("an open head names an operation exactly when its sequence is past zero")
            }
            OriginAnswer::Committed { op, .. }
            | OriginAnswer::Refused { op, .. }
            | OriginAnswer::Reconcile { op }
                if outstanding != Some(*op) =>
            {
                Err("the answer names no outstanding edit")
            }
            OriginAnswer::Committed { op, head }
                if self.head.and_then(|h| h.seq.checked_add(1)) != Some(head.seq)
                    || head.last_op != Some(*op) =>
            {
                Err("the committed head does not follow the settled head")
            }
            OriginAnswer::Window { read, .. }
                if self.reading.map(|(live, _)| live) != Some(*read) =>
            {
                Err("the window answers no live read")
            }
            OriginAnswer::Window {
                rows: Ok((head, rows)),
                ..
            } => {
                if self.head != Some(*head) {
                    Err("the window is not at the settled head")
                } else if rows.len() > limit {
                    Err("the window holds more rows than its read asked for")
                } else if !ascending(rows) {
                    Err("the window's keys are not strictly ascending")
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        }
    }

    /// Whether `answer` is the live read's window at a head past the settled one while an
    /// edit is outstanding: the port committed that edit before it read. Not malformed: the
    /// read is cancelled and read again once the edit's answer lands.
    #[inline]
    pub fn ahead(&self, answer: &OriginAnswer) -> bool {
        let OriginAnswer::Window {
            read,
            rows: Ok((head, _)),
        } = answer
        else {
            return false;
        };
        self.reading.map(|(live, _)| live) == Some(*read)
            && self.outstanding.is_some()
            && self.head.is_some_and(|settled| head.seq > settled.seq)
    }

    /// Cancel the live read whose window is [`OriginState::ahead`]; the outstanding edit's
    /// answer demands the read again, once.
    #[inline]
    pub fn cancel_ahead(&mut self) {
        self.reading = None;
        self.reread = true;
    }

    /// A presented row's key.
    #[inline]
    fn key_of<'v>(&self, row: &'v Value) -> Option<&'v str> {
        match row {
            Value::Record(fields) => fields.get(self.key_index).and_then(Value::as_str),
            _ => None,
        }
    }

    /// Demand a read of the window at the settled head; it supersedes any live read.
    #[inline]
    fn demand_read(&mut self) {
        // Wrapping would take 2^64 demands.
        self.reads += 1;
        self.reading = Some((self.reads, self.limit));
        self.count(|c| c.reads += 1);
        self.work.push(OriginWork::Read {
            read: self.reads,
            limit: self.limit,
        });
    }

    /// The end of one runner commit: a commit that stood keeps its staged points for the
    /// public turn; a refused one drops them with its other effects (its draws stay
    /// recorded).
    #[inline]
    pub fn concluded(&mut self, refused: bool) {
        let capture = self.capture.get_mut();
        let staged = std::mem::take(&mut capture.staged);
        if !refused {
            capture.kept.join(staged);
        }
    }

    /// Owe `writes`, each replacing what is owed for its slot.
    #[inline]
    fn owe(&mut self, writes: Vec<(SlotsId, Value)>) {
        self.refused_publication &= writes.is_empty();
        for (slot, value) in writes {
            self.owed.retain(|(owed, _)| *owed != slot);
            self.owed.push((slot, value));
        }
    }

    #[inline]
    fn draw(&self, capture: &mut Capture, site: usize, pc: usize) -> Result<[u8; 16], Trap> {
        let turn = capture.evaluations;
        let site = site as u32;
        let bytes = match &mut capture.draws {
            Draws::Live(source) => source().to_vec(),
            Draws::Replay(left) => {
                let refusal = match left.front() {
                    None => Some(DrawRefusal::Missing { turn, site }),
                    Some(next) if next.turn != turn => Some(DrawRefusal::Missing { turn, site }),
                    Some(next) if next.site != site => Some(DrawRefusal::Order {
                        turn,
                        site,
                        recorded: next.site,
                    }),
                    Some(next) if next.bytes.len() != 16 => Some(DrawRefusal::Truncated {
                        turn,
                        site,
                        len: next.bytes.len(),
                    }),
                    Some(_) => None,
                };
                if let Some(refusal) = refusal {
                    capture.refusal = Some(refusal);
                    return Err(refusal.trap(pc));
                }
                left.pop_front().expect("checked").bytes
            }
        };
        capture.record.push(RecordedDraw {
            turn,
            site,
            bytes: bytes.clone(),
        });
        Ok(bytes.try_into().expect("a live draw is 16 bytes"))
    }
}

#[inline]
fn hex(bytes: [u8; 16]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

#[inline]
fn failure_value(code: &str, message: &str, reason: &str) -> Value {
    Value::some(Value::record(vec![
        Value::str(code),
        Value::str(message),
        Value::str(reason),
    ]))
}

#[inline]
fn refusal_value(why: &PortRefusal) -> Value {
    failure_value(why.code, &why.message, &why.reason)
}

#[inline]
fn refused(pc: usize, capability: &'static str) -> Trap {
    Trap::MissingCapability { pc, capability }
}

const NOT_A_ROW: &str = "a write argument that returns a row of the declared fields";

/// A row argument as the port takes it: a record of the declared fields' kinds, with the
/// made key inserted at its field for an add, every number finite. Otherwise the fix.
#[inline]
fn row(
    kinds: &[TypeKind],
    value: &Value,
    key: Option<(usize, String)>,
) -> Result<Vec<Field>, &'static str> {
    let Value::Record(given) = value else {
        return Err(NOT_A_ROW);
    };
    let mut values: Vec<Value> = given.iter().cloned().collect();
    if let Some((at, key)) = key {
        if at > values.len() {
            return Err(NOT_A_ROW);
        }
        values.insert(at, Value::str(&key));
    }
    if values.len() != kinds.len() {
        return Err(NOT_A_ROW);
    }
    values
        .iter()
        .zip(kinds)
        .map(|(value, kind)| match (value, kind) {
            (Value::Number(n), TypeKind::Number) if n.is_finite() => Ok(Field::Number(*n)),
            (Value::Number(_), TypeKind::Number) => {
                Err("a finite number in each number field of a written row")
            }
            (Value::Bool(b), TypeKind::Bool) => Ok(Field::Bool(*b)),
            (value, TypeKind::String) => (value.as_str())
                .map(|s| Field::Text(s.to_owned()))
                .ok_or(NOT_A_ROW),
            _ => Err(NOT_A_ROW),
        })
        .collect()
}

impl<D: DataSource> Runner<D> {
    /// An action body's evaluation; a selected collection captures its write points.
    #[inline(always)]
    pub(super) fn eval_action<E>(
        &self,
        eval: E,
        action: ActionsId,
        body: exact_plan::Code,
        env: &Env<'_>,
        allowed: &[u32],
    ) -> Result<Outcome, Trap>
    where
        E: FnOnce(&[u8], &Env<'_>, &[u32]) -> Result<Outcome, Trap>,
    {
        match D::origin_hooks() {
            Some(hooks) => (hooks.action)(self, action, self.plan.code(body), env, allowed),
            None => eval(self.plan.code(body), env, allowed),
        }
    }

    fn origin(&self) -> Option<&OriginState> {
        D::origin_hooks().and_then(|hooks| (hooks.state)(&self.data))
    }

    fn origin_mut(&mut self) -> Option<&mut OriginState> {
        D::origin_hooks().and_then(|hooks| (hooks.state_mut)(&mut self.data))
    }

    fn capture(
        &self,
        action: ActionsId,
        body: &[u8],
        env: &Env<'_>,
        allowed: &[u32],
    ) -> Result<Outcome, Trap> {
        let Some(state) = self.origin() else {
            return vm::eval(body, env, allowed);
        };
        let Some((offsets, sites)) = state.markers.get(&action.0) else {
            return vm::eval(body, env, allowed);
        };
        let mut capture = state.capture.borrow_mut();
        capture.evaluations += 1;
        // The bound is over the public turn: what its earlier commits kept and staged.
        let before = capture.staged.points.len() + capture.kept.points.len();
        let decl = &state.declaration;
        let shape = self.plan.type_(decl.shape);
        let kinds: Vec<TypeKind> = (shape.fields.iter())
            .map(|id| self.plan.type_(self.plan.field(id).ty).kind)
            .collect();
        let mut points = Vec::new();
        let mut named = Vec::new();
        // A status load in an argument sees the pre-turn snapshot: a named write's slots that
        // an earlier commit of this public turn wrote read as they were before the turn.
        let snapshot = (!capture.kept.named.is_empty()).then(|| {
            let mut slots = env.slots.to_vec();
            for n in &capture.kept.named {
                slots[n.pending.0 as usize] = n.before.0.clone();
                slots[n.result.0 as usize] = n.before.1.clone();
            }
            slots
        });
        let arguments = match &snapshot {
            Some(slots) => Env { slots, ..*env },
            None => *env,
        };
        let mut outcome = vm::marked::eval_marked(body, env, allowed, offsets, |at, locals| {
            let index = sites[at];
            let site = &decl.sites[index];
            let pc = site.statement_offset as usize;
            // A reached add takes its draw at the marker, before its argument runs (§3).
            let made = match site.operation {
                Operation::Add => Some(hex(state.draw(&mut capture, index, pc)?)),
                _ => None,
            };
            if before + points.len() == MAX_POINTS {
                let fix = "at most eight collection points in one turn: split the action";
                return Err(refused(pc, fix));
            }
            let code = self.plan.code(site.argument);
            let value = vm::marked::eval_argument(code, &arguments, locals)?;
            let point = match (site.operation, made) {
                (Operation::Remove, _) => (value.as_str())
                    .map(|key| Point::Remove(key.into()))
                    .ok_or("a remove argument that returns the key string"),
                (Operation::Put, _) => row(&kinds, &value, None).map(Point::Put),
                (_, key) => row(&kinds, &value, key.map(|k| (state.key_index, k))).map(Point::Add),
            };
            let point = point.map_err(|fix| refused(pc, fix))?;
            if let (Some(pending), Some(result)) = (site.pending, site.result) {
                if !named.iter().any(|n: &Named| n.result == result) {
                    let slot = |s: SlotsId| self.slots[s.0 as usize].clone();
                    named.push(Named {
                        pending,
                        result,
                        before: (slot(pending), slot(result)),
                    });
                }
            }
            points.push(point);
            Ok(())
        })?;
        if let Draws::Replay(left) = &capture.draws {
            if let Some(next) = left.front().filter(|d| d.turn == capture.evaluations) {
                let refusal = DrawRefusal::Extra {
                    turn: next.turn,
                    site: next.site,
                };
                capture.refusal = Some(refusal);
                return Err(refusal.trap(body.len()));
            }
        }
        state.count(|c| c.captures += points.len());
        if points.is_empty() {
            return Ok(outcome);
        }
        // Admission is prepared here, so its status writes publish with this turn.
        let busy = match state.phase {
            Phase::Open if state.outstanding.is_some() => Some((
                "collection-busy",
                "wait for the outstanding edit's outcome, then submit again",
            )),
            Phase::Open if state.counter == u64::MAX => Some((
                "collection-exhausted",
                "reopen the collection under a new writer epoch",
            )),
            Phase::Open => None,
            Phase::Opening | Phase::Reading => Some((
                "collection-opening",
                "wait for the collection to open, then submit again",
            )),
            Phase::Failed => Some((
                "collection-unavailable",
                "reopen the collection; its rows are kept",
            )),
            Phase::Reconciling => Some((
                "collection-recovery",
                "reopen and reconcile the pending operation",
            )),
        };
        for &Named {
            pending, result, ..
        } in &named
        {
            match busy {
                None => {
                    outcome.writes.push((pending.0, Value::Bool(true)));
                    outcome.writes.push((result.0, Value::Option(None)));
                }
                Some((code, message)) => {
                    let reason = "admission";
                    outcome
                        .writes
                        .push((result.0, failure_value(code, message, reason)));
                }
            }
        }
        let journal = busy.filter(|_| named.is_empty()).map(|(code, message)| {
            format!(
                "write to {} refused at admission ({code}): {message}",
                decl.name
            )
        });
        capture.staged.join(Staged {
            points,
            named,
            admit: busy.is_none(),
            journal,
        });
        Ok(outcome)
    }

    /// The end of a public turn, called by the selected engine once the turn's record is
    /// written. An accepted turn releases one edit holding every point its commits kept, in
    /// execution order (or journals its refusal at admission); any other verdict discards
    /// them, and owes back the statuses a commit that stood wrote for them, unless a newer
    /// value is already owed. `true` when the turn was accepted and something is owed that
    /// no refused publication has met since anything was owed anew or a turn that `wrote` a
    /// slot: the engine then publishes it after its public entry ([`Runner::origin_publish`]).
    #[doc(hidden)]
    pub fn origin_turn_ended(&mut self, accepted: bool, wrote: bool) -> bool {
        let Some(state) = self.origin_mut() else {
            return false;
        };
        let capture = state.capture.get_mut();
        capture.staged = Staged::default();
        let kept = std::mem::take(&mut capture.kept);
        if !accepted {
            for Named {
                pending,
                result,
                before,
            } in kept.named
            {
                for (slot, value) in [(pending, before.0), (result, before.1)] {
                    if !state.owed.iter().any(|(owed, _)| *owed == slot) {
                        state.owed.push((slot, value));
                        state.refused_publication = false;
                    }
                }
            }
            return false;
        }
        state.refused_publication &= !wrote;
        // This attempt is the newest of each named write, and its status replaces what an
        // earlier answer still owes those slots.
        let mut attempts = Vec::new();
        for &Named {
            pending, result, ..
        } in &kept.named
        {
            let attempt = state.attempts.entry(result.0).or_default();
            *attempt += 1;
            attempts.push((pending, result, *attempt));
            let admit = kept.admit;
            state
                .owed
                .retain(|(slot, _)| *slot != result && !(admit && *slot == pending));
        }
        let mut line = None;
        if kept.points.is_empty() {
            // Nothing was reached.
        } else if kept.admit {
            let head = state.head.expect("an open collection has a settled head");
            state.counter += 1;
            let op = Op {
                epoch: state.epoch,
                counter: state.counter,
            };
            state.count(|c| {
                c.edits += 1;
                c.head_uses += 1;
            });
            state.work.push(OriginWork::Edit {
                op,
                expected: head,
                points: kept.points,
            });
            state.outstanding = Some(Outstanding {
                op,
                named: attempts,
            });
        } else {
            line = kept.journal;
        }
        let due = !state.owed.is_empty() && !state.refused_publication;
        if let Some(line) = line {
            self.log(line);
        }
        due
    }

    /// Publish what is owed, as a public turn of its own after an accepted one. Refused,
    /// all of it stays owed.
    #[doc(hidden)]
    pub fn origin_publish(&mut self) -> Result<CommitReceipt, RunnerError> {
        let result = self.publish_owed("collection projection published", None);
        // A publication committed before a later step failed stands as an accepted one does:
        // none of it stays owed, so it is not a refused one.
        let stood = result
            .as_ref()
            .map_or_else(RunnerError::committed, |_| true);
        self.origin_mut().expect("present").refused_publication = !stood;
        self.arm_next(stood);
        result
    }

    /// Apply a port answer (LLP 1172.026.006 §4–6): the port's facts at once, its
    /// projection in its own turn, owed until a turn that carries it stands. An answer that
    /// does not fit the outstanding work is refused and changes nothing.
    #[doc(hidden)]
    pub fn origin_answer(&mut self, answer: OriginAnswer) -> Result<CommitReceipt, RunnerError> {
        let refuse = |why: &str| RunnerError::Data {
            resource: "collection".into(),
            error: DataError::Unavailable(why.into()),
        };
        let Some(state) = self.origin() else {
            return Err(refuse("this runner has no collection"));
        };
        state.fits(&answer).map_err(refuse)?;
        let decl = &state.declaration;
        let (pending, current, failure) = (decl.pending, decl.current, decl.failure);
        let mut writes: Vec<(SlotsId, Value)> = Vec::new();
        let mut read = false;
        let mut journal = None;
        let presented = match &answer {
            OriginAnswer::Window {
                rows: Ok((_, rows)),
                ..
            } => Some(self.present(state, rows)),
            _ => None,
        };
        let state = self.origin_mut().expect("present");
        let what = match answer {
            OriginAnswer::Opened(Ok(head)) => {
                state.head = Some(head);
                state.phase = Phase::Reading;
                read = true;
                "collection opened"
            }
            OriginAnswer::Opened(Err(why)) => {
                writes.push((pending, Value::Bool(false)));
                writes.push((failure, refusal_value(&why)));
                state.phase = Phase::Failed;
                "collection open refused"
            }
            OriginAnswer::Committed { head, .. } => {
                let named = state.outstanding.take().expect("fits").named;
                for (pending, _, _) in named {
                    writes.push((pending, Value::Bool(false)));
                }
                state.head = Some(head);
                state.reread = false;
                read = true;
                "collection edit committed"
            }
            OriginAnswer::Refused { why, .. } => {
                let named = state.outstanding.take().expect("fits").named;
                read = std::mem::take(&mut state.reread);
                if named.is_empty() {
                    journal = Some(format!(
                        "write to {} refused ({}): {}",
                        state.declaration.name, why.reason, why.message
                    ));
                }
                // Only the latest attempt sets failure.
                for (pending, result, attempt) in named {
                    writes.push((pending, Value::Bool(false)));
                    if state.attempts.get(&result.0) == Some(&attempt) {
                        writes.push((result, refusal_value(&why)));
                    }
                }
                "collection edit refused"
            }
            OriginAnswer::Reconcile { .. } => {
                // Final in this slice: every later answer is refused (`Phase::Reconciling`).
                writes.push((
                    failure,
                    failure_value(
                        "collection-recovery",
                        "reopen and reconcile the pending operation",
                        "RecoveryRequired",
                    ),
                ));
                state.phase = Phase::Reconciling;
                "collection edit needs reconciliation"
            }
            OriginAnswer::Window { rows: Err(why), .. } => {
                state.reading = None;
                writes.push((pending, Value::Bool(false)));
                writes.push((current, Value::Bool(false)));
                writes.push((failure, refusal_value(&why)));
                state.phase = Phase::Failed;
                "collection window refused"
            }
            OriginAnswer::Window { rows: Ok(_), .. } => {
                state.reading = None;
                writes.push((state.window, presented.expect("a window")));
                if state.first_window {
                    writes.push((pending, Value::Bool(false)));
                    writes.push((current, Value::Bool(true)));
                    state.owed_opens = true;
                }
                "collection window presented"
            }
        };
        state.owe(writes);
        if read {
            state.demand_read();
        }
        let result = self.publish_owed(what, journal);
        // A publication committed before a later step failed stands as an accepted one does.
        let stood = result
            .as_ref()
            .map_or_else(RunnerError::committed, |_| true);
        self.arm_next(stood);
        result
    }

    /// One turn that publishes everything owed; if it is refused, all of it stays owed.
    /// A publication whose document advanced stands, whatever failed after it.
    fn publish_owed(
        &mut self,
        what: &str,
        journal: Option<String>,
    ) -> Result<CommitReceipt, RunnerError> {
        let state = self.origin_mut().expect("present");
        state.count(|c| c.publications += 1);
        let owed = std::mem::take(&mut state.owed);
        let checkpoint = self.checkpoint();
        for (slot, value) in &owed {
            self.slots[slot.0 as usize] = value.clone();
        }
        if let Some(line) = journal {
            self.log(line);
        }
        let result = self
            .settle(false)
            .and_then(|_| self.gate_step())
            .and_then(|_| self.update());
        let stood = self.conclude(checkpoint, &result);
        self.log_outcome(what, &result);
        let state = self.origin_mut().expect("present");
        if !stood {
            let newer = std::mem::replace(&mut state.owed, owed);
            state.owe(newer);
        } else if std::mem::take(&mut state.owed_opens) {
            state.first_window = false;
            state.phase = Phase::Open;
        }
        result
    }

    /// The presented window: rows whose key and contents are unchanged keep their value,
    /// so the keyed region rebinds only entering and changed rows.
    fn present(&self, state: &OriginState, incoming: &[Value]) -> Value {
        // Each row the projection traverses is counted where it is visited.
        let visited = std::cell::Cell::new(0);
        let key_of = |row: &Value| {
            visited.set(visited.get() + 1);
            state.key_of(row).map(str::to_owned)
        };
        let mut old: BTreeMap<String, Value> = match &self.slots[state.window.0 as usize] {
            Value::List(items) => items
                .iter()
                .filter_map(|row| key_of(row).map(|key| (key, row.clone())))
                .collect(),
            _ => BTreeMap::new(),
        };
        let (mut entering, mut changed) = (0, 0);
        let rows: Vec<Value> = incoming
            .iter()
            .map(|row| match key_of(row).and_then(|key| old.remove(&key)) {
                Some(kept) if crate::compare::equivalent(&kept, row) => kept,
                Some(_) => {
                    changed += 1;
                    row.clone()
                }
                None => {
                    entering += 1;
                    row.clone()
                }
            })
            .collect();
        let leaving = old.len();
        state.count(|c| {
            c.projected += visited.get();
            c.read_rows += incoming.len();
            c.entering += entering;
            c.changed += changed;
            c.leaving += leaving;
        });
        Value::list(rows)
    }
}
