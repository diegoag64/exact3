//! The web's disposition of every expression operation and standard function
//! the plan names: how the page's script prints it, or why it is refused. Two
//! exhaustive matches over the generated `Opcode` and `Stdlib`, so a row the
//! plan's table adds does not compile here until it has a disposition
//! (LLP 1177.010 W1). The check over this table is `expr_tests.rs`, against
//! the runner and the browser's recorded results (`web/tests/expr-chrome.json`).

use crate::plan::Plan;
use crate::projection::props::idref::IdText;
use crate::resource::{guarded, quote, slots, transactional};
use exact_plan::{Code, Opcode, Stdlib, TypeKind, TypesId, Value};
use exact_runner::vm::instructions;
use std::collections::{BTreeMap, BTreeSet};

/// What the web does with one operation or function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// Printed in the page's script in this form; `$name` is a helper emitted
    /// only into a page that reaches it. A call whose arguments are constant
    /// is folded at build by the runner's own function instead.
    Lowered(&'static str),
    /// Lowered, and compared by another fixture, which the reason names.
    Elsewhere(&'static str),
    /// Not lowered; the reason says what lowering it waits on.
    Refused(&'static str),
}

const ACTION: &str = "an action's parameter or effect, lowered into the page's turn; compared by the press, feed and saves fixtures";
const GEOMETRY: &str = "an action's layout read; the page carries no layout reader";
const INTL: &str =
    "the runner's format tables; the page's Intl output is not yet compared with them";
const ROUTER: &str = "a router move the route shell does not lower yet";
const NATIVE: &str = "a native host's command or attributes, with no web carrier";

/// The disposition of operation `op`.
#[rustfmt::skip]
pub(crate) const fn opcode(op: Opcode) -> Disposition {
    use Disposition::*;
    use Opcode as O;
    match op {
        O::Number | O::Bool | O::Str => Lowered("a literal"),
        O::None => Lowered("null"),
        O::Some => Lowered("its value; an option inside an option is refused"),
        O::Unit => Lowered("undefined"),
        O::LoadSlot => Lowered("the page's state variable"),
        O::LoadDerive => Lowered("a kept derive slot, pulled from its declared inputs"),
        O::LoadResource => Lowered("resources[i].value"),
        O::LoadItem | O::LoadIndex | O::LoadBound => Lowered("the name its enclosing row or arm binds, by depth"),
        O::Field => Lowered("{0}[i]"),
        O::Record | O::List => Lowered("[{0},{1}]"),
        O::Add | O::Concat => Lowered("({0}+{1})"),
        O::Sub => Lowered("({0}-{1})"),
        O::Mul => Lowered("({0}*{1})"),
        O::Div => Lowered("({0}/{1})"),
        O::Rem => Lowered("({0}%{1})"),
        O::Neg => Lowered("(-{0})"),
        O::Eq | O::Ne => Lowered("({0}==={1}) beside a scalar, else equal({0},{1})"),
        O::Lt => Lowered("({0}<{1})"),
        O::Le => Lowered("({0}<={1})"),
        O::Gt => Lowered("({0}>{1})"),
        O::Ge => Lowered("({0}>={1})"),
        O::Not => Lowered("(!{0})"),
        O::Jump | O::JumpIfFalse | O::JumpIfNone => Lowered("a conditional expression or statements, with equal arm stack shapes"),
        O::Unwrap | O::Pop | O::BindLocal | O::DropLocal | O::Return => Lowered("the stack discipline it states"),
        O::LoadLocal => Lowered("the local, by its index from the first"),
        O::Call => Lowered("by the function's own disposition"),
        O::Map => Lowered("{0}.map((x,i)=>body)"),
        O::Filter => Lowered("{0}.filter((x,i)=>body)"),
        O::PendingResource => Lowered("resources[i].pending"),
        O::FailedResource => Lowered("resources[i].failed"),
        O::FailureResource => Lowered("resources[i].failure"),
        O::LoadParam | O::StoreSlot | O::Send | O::Refresh | O::PendingMutation | O::FailedMutation
        | O::FailureMutation => Elsewhere(ACTION),
        O::CurrentResource => Refused("the page's resource keeps no record of the call arguments its value answers"),
        O::Command => Elsewhere("the declared browser command table, released after commit"),
        O::NativeProps => Refused(NATIVE),
    }
}

/// The disposition of standard function `f`.
#[rustfmt::skip]
pub(crate) const fn function(f: Stdlib) -> Disposition {
    use Disposition::*;
    use Stdlib as F;
    match f {
        F::Length => Lowered("{0}.length"),
        F::IsEmpty => Lowered("({0}.length===0)"),
        F::ToString => Lowered("String({0})"),
        F::Floor => Lowered("Math.floor({0})"),
        F::Ceil => Lowered("Math.ceil({0})"),
        F::Round => Lowered("Math.round({0})"),
        F::Max => Lowered("Math.max({0},{1})"),
        F::Min => Lowered("Math.min({0},{1})"),
        F::Includes => Lowered("{0}.includes({1})"),
        F::IndexOf => Lowered("{0}.indexOf({1})"),
        F::StartsWith => Lowered("{0}.startsWith({1})"),
        F::EndsWith => Lowered("{0}.endsWith({1})"),
        F::Trim => Lowered("{0}.trim()"),
        F::ToLowerCase => Lowered("{0}.toLowerCase()"),
        F::ToUpperCase => Lowered("{0}.toUpperCase()"),
        F::EncodeURIComponent => Lowered("encodeURIComponent({0})"),
        F::Join => Lowered("{0}.join({1})"),
        F::Concat => Lowered("{0}.concat({1})"),
        F::Flat => Lowered("{0}.flat()"),
        F::Sum => Lowered("{0}.reduce((s,x)=>s+x,0)"),
        F::First => Lowered("({0}[0]??null)"),
        F::At => Lowered("({0}.at({1})??null)"),
        F::ReplaceAll => Lowered("{0}.replaceAll({1},{2}).toWellFormed()"),
        F::Split => Lowered("{0}.split({1}).map(p=>p.toWellFormed())"),
        F::Slice => Lowered("$slice({0},{1},{2})"),
        F::ParseNumber => Lowered("$num({0})"),
        F::ToFixed => Lowered("$fixed({0},{1})"),
        F::Range => Lowered("$range({0})"),
        F::SortBy => Lowered("$sort({0},{1},{2})"),
        F::Sin | F::Cos => Refused("Math.sin and Math.cos may differ in the last bits, and Chrome's do from the runner's (sin(2.5)); the page would need the runner's routine"),
        F::Map | F::Filter => Refused("never a call: the compiler writes the Map and Filter operations"),
        F::Push | F::Replace | F::Go | F::Open | F::Stack | F::Top | F::SearchParam | F::EncodeRouteSegment
        | F::Fragment | F::Back | F::Select => Elsewhere("a route function, lowered by routes::call where the page carries a router; compared by the routes check"),
        F::Depth | F::Params => Refused(ROUTER),
        F::FormatTime => Lowered("$time({0},{1},{2})"),
        F::FormatDate | F::FormatNumber | F::FormatDecimal | F::FormatDay | F::CalendarDiff => Refused(INTL),
        F::T => Refused("the plan's localized strings are not carried to the page"),
        F::PerformanceNow => Elsewhere("the elapsed time sampled once for an admitted timer action"),
        F::Frame | F::Measure | F::RangeFrame | F::ElementFromPoint | F::ElementsFromPoint | F::QuerySelectorAll => Refused(GEOMETRY),
        F::SharedFiles => Refused("a received share's files, which the web host does not receive"),
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Helper {
    Equal,
    Slice,
    Number,
    Parsed,
    Fixed,
    Range,
    Time,
    Sort,
}

impl Helper {
    pub(crate) fn require(self, plan: &Plan) {
        let bits = &plan.facts.expr_helpers;
        bits.set(bits.get().with(self));
    }

    pub(crate) fn needed(self, plan: &Plan) -> bool {
        plan.facts.expr_helpers.get().has(self)
    }

    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Equal => "const equal=(a,b)=>a===b||(Array.isArray(a)&&Array.isArray(b)&&a.length===b.length&&a.every((v,i)=>equal(v,b[i])));",
            Self::Slice => "const $slice=(v,a,b)=>typeof v=='string'?v.slice(a,b).toWellFormed():v.slice(a,b);",
            Self::Number => "const $num=s=>{s=s.trim();if(!/^[+-]?(\\d+\\.?\\d*|\\.\\d+)([eE][+-]?\\d+)?$/.test(s))return null;const n=+s;return isFinite(n)&&(n||!/[1-9]/.test(s.split(/e/i)[0]))?n:null};",
            Self::Parsed => include_str!("number-rows.js"),
            Self::Fixed => "const $fixed=(n,d)=>isFinite(n)?n.toFixed(d):'';",
            Self::Range => "const $range=n=>{if(!(n>=0&&n%1===0))throw Error('RangeCount');return Array.from({length:n},(_,i)=>i)};",
            Self::Time => "const $time=(t,o,s)=>{const w=Math.trunc(t)+o*6e4;if(!isFinite(w)||Math.abs(o)>1080||w<-621355968e5||w>2534023007999.99e2)return'';const m=Math.floor((w%864e5+864e5)%864e5/6e4),h=m/60|0,d=h%12||12;return(s=='2-digit'&&d<10?'0':'')+d+':'+String(m%60).padStart(2,'0')+(h<12?' AM':' PM')};",
            Self::Sort => "const $sort=(a,k,d)=>{const c=(x,y)=>(x=x!==x?0:x,y=y!==y?0:y,x<y?-1:x>y?1:0);return a.map((_,i)=>i).sort((i,j)=>d?c(k[j],k[i]):c(k[i],k[j])).map(i=>a[i])};",
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Helpers(u8);

impl Helpers {
    fn with(self, helper: Helper) -> Self {
        Self(self.0 | 1 << helper as u8)
    }

    fn has(self, helper: Helper) -> bool {
        self.0 & (1 << helper as u8) != 0
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) fn definitions(self, development: bool, has_equality: bool) -> Checked<String> {
        use Helper::*;
        let selected = if self.has(Parsed) {
            self.with(Number)
        } else {
            self
        };
        let mut definitions = String::new();
        for helper in [Equal, Slice, Number, Parsed, Fixed, Range, Time, Sort] {
            if !selected.has(helper) {
                continue;
            }
            match helper {
                Equal if has_equality => (),
                Number if development => {
                    definitions.push_str(&crate::turn_work::number(Number.source())?)
                }
                _ => definitions.push_str(helper.source()),
            }
        }
        Ok(definitions)
    }
}

pub(crate) fn finite_helper(plan: &Plan) -> &'static str {
    if plan.facts.expr_finite.get() {
        include_str!("finite.js")
    } else {
        ""
    }
}

pub(crate) const SCRIPT_START: &str = "<script>(()=>{";

pub(crate) fn script(
    plan: &Plan,
    mut script: String,
    has_equality: bool,
    has_url_prelude: bool,
    census: &crate::census::Census,
) -> Checked<String> {
    let mut definitions = crate::head::helper(plan, census);
    definitions.push_str(
        &plan
            .facts
            .expr_helpers
            .get()
            .definitions(plan.facts.development, has_equality)?,
    );
    definitions.push_str(crate::routes::encoder(plan, has_url_prelude));
    script.insert_str(SCRIPT_START.len(), &definitions);
    Ok(script)
}

/// Each region is a frame, including branches that bind no row index.
pub(crate) fn indexed(plan: &Plan) -> bool {
    *plan.facts.indexed.get_or_init(|| indexed_fact(plan))
}
fn indexed_fact(plan: &Plan) -> bool {
    crate::active::walk(
        plan,
        plan.bindings
            .iter()
            .map(|b| b.expr)
            .chain(plan.regions.iter().flat_map(|r| [r.subject, r.key]))
            .chain(
                plan.handlers
                    .iter()
                    .flat_map(|h| h.args.iter().map(move |a| plan.arg(a).expr)),
            )
            .chain(plan.handlers.iter().map(|h| plan.action(h.action).body))
            .collect(),
    )
    .iter()
    .any(|i| i.op == Opcode::LoadIndex)
}

/// The names the rows and arms around an expression bind, outermost first,
/// one frame a row or arm, as the runner pushes them (LoadItem, LoadIndex and
/// LoadBound count frames from the innermost).
type Frame = (Option<String>, Option<String>, bool, Option<u32>);

#[derive(Clone, Default)]
pub(crate) struct Scope {
    pub turns: bool,
    pub(crate) timer_clock: bool,
    pub(crate) root_background: bool,
    pub(crate) flat: bool,
    pub(crate) instances: bool,
    pub(crate) parent_keys: bool,
    pub alternatives: bool,
    pub(crate) dimension_strings: bool,
    pub(crate) finite_items: bool,
    startup: bool,
    prove_id_text: bool,
    command_args: Option<exact_plan::ArgsRange>,
    frames: Vec<Frame>,
    // The innermost frames still exist where an owner's expression runs.
    shift: u32,
}

impl Scope {
    pub(crate) fn with_command_args(&self, args: exact_plan::ArgsRange) -> Self {
        Self {
            command_args: Some(args),
            ..self.clone()
        }
    }
    /// The name the next frame binds its item or match value to.
    pub fn next(&self, joined: bool) -> String {
        match self.visible_frames().len() {
            n if n == 0 || joined => "v".into(),
            n => format!("v{n}"),
        }
    }
    /// The scope inside a row or arm binding `value` and `index`, by name;
    /// `failure` when the value is a resource's failure record.
    pub fn with(&self, value: Option<String>, index: Option<String>, failure: bool) -> Scope {
        debug_assert_eq!(self.shift, 0);
        let mut inner = self.clone();
        inner.frames.push((value, index, failure, None));
        inner
    }
    pub fn in_region(mut self, region: u32) -> Self {
        self.frames.last_mut().expect("a region adds a frame").3 = Some(region);
        self
    }
    pub fn at_arm(plan: &Plan, arm: exact_plan::ArmsId) -> Self {
        fn ancestry(plan: &Plan, arm: exact_plan::ArmsId, out: &mut Vec<exact_plan::ArmsId>) {
            let region = plan.region(plan.arm(arm).region);
            let mut parent = region.parent;
            let mut enclosing = region.arm;
            while let Some(id) = parent {
                let node = plan.node(id);
                parent = node.parent;
                enclosing = node.arm;
            }
            if let Some(outer) = enclosing {
                ancestry(plan, outer, out);
            }
            out.push(arm);
        }
        let mut arms = vec![];
        ancestry(plan, arm, &mut arms);
        arms.into_iter().fold(Self::default(), |scope, arm| {
            let region = plan.region(plan.arm(arm).region);
            let value = scope.next(crate::routes::joined(plan));
            let bound = region.kind == exact_plan::RegionKind::Each
                || region.kind == exact_plan::RegionKind::Match
                    && region.arms.iter().next() == Some(arm);
            let index = (region.kind == exact_plan::RegionKind::Each && indexed(plan))
                .then(|| format!("x{}", value.trim_start_matches('v')));
            let failure =
                lower(plan, region.subject, &scope).is_ok_and(|v| v.ends_with(".failure"));
            scope
                .with(bound.then_some(value), index, failure)
                .in_region(plan.arm(arm).region.0)
        })
    }
    pub(crate) fn owner(&self, plan: &Plan, owner: Option<exact_plan::ArmsId>) -> Checked<Self> {
        let frames = plan
            .owner_frames(self.visible_frames(), owner, |f| f.3)
            .ok_or("derive owner is outside its lexical scope")?;
        Ok(Self {
            shift: (self.frames.len() - frames.len()) as u32,
            timer_clock: false,
            ..self.clone()
        })
    }
    pub(crate) fn slot(&self, plan: &Plan, id: u32, index: usize) -> String {
        if self.instances && plan.slots[id as usize].owner.is_some() {
            format!("(routeLocal({index},k).value)")
        } else {
            format!("s{index}")
        }
    }
    pub(crate) fn shift(&self) -> u32 {
        self.shift
    }
    pub(crate) fn values(&self, plan: &Plan) -> Vec<String> {
        self.visible_frames()
            .iter()
            .enumerate()
            .flat_map(|(i, (value, index, ..))| {
                if crate::routes::joined(plan) {
                    let at = self.frames.len() - 1 - i;
                    let mut values = vec![format!("items[{at}]")];
                    if crate::expr::indexed(plan) {
                        values.push(format!("indices[{at}]"));
                    }
                    values
                } else {
                    value.iter().chain(index.iter()).cloned().collect()
                }
            })
            .collect()
    }
    fn visible_frames(&self) -> &[Frame] {
        &self.frames[..self.frames.len() - self.shift as usize]
    }
    fn frame(&self, depth: u64) -> Option<&Frame> {
        self.visible_frames().iter().rev().nth(depth as usize)
    }
    pub(crate) fn frame_region(&self, depth: u64) -> Option<exact_plan::RegionsId> {
        self.frame(depth)?.3.map(exact_plan::RegionsId)
    }
    pub(crate) fn only_item_frame(&self, region: exact_plan::RegionsId) -> bool {
        self.shift == 0
            && self
                .frames
                .iter()
                .filter(|frame| frame.0.is_some())
                .map(|frame| frame.3)
                .eq([Some(region.0)])
    }
    pub(crate) fn in_region_scope(&self, region: exact_plan::RegionsId) -> bool {
        self.visible_frames()
            .iter()
            .any(|frame| frame.3 == Some(region.0))
    }
    fn record_outer_item_read(&self, plan: &Plan, depth: u64) {
        if !plan.facts.flat_view.get() {
            return;
        }
        let Some(frame) = self.frame_region(depth) else {
            return;
        };
        plan.facts.outer_item_reads.borrow_mut().extend(
            self.frames
                .iter()
                .rev()
                .take(depth as usize + self.shift as usize)
                .filter_map(|child| Some((frame, exact_plan::RegionsId(child.3?)))),
        );
    }
    pub(crate) fn item(&self, depth: u64, joined: bool) -> Option<String> {
        if joined {
            Some(format!("items[{}]", depth + u64::from(self.shift)))
        } else {
            self.frame(depth)?.0.clone()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartupRecord {
    Router,
    Entry,
}

/// A printed value: its script, whether it is a number, string or bool,
/// whether it is an option, a failure record, and its value when the build
/// knows it.
#[derive(Clone, Default)]
struct Entry {
    js: String,
    scalar: bool,
    option: bool,
    failure: bool,
    startup_record: Option<StartupRecord>,
    value: Option<Value>,
    id_text: Option<Box<IdText>>,
    choice: Option<Box<(String, Entry, Entry)>>,
    negates: Option<String>,
    binding: Option<(String, usize)>,
    projection: Option<(String, u32)>,
    slot: Option<u32>,
    carried: bool,
    forwards: bool,
}

impl Entry {
    fn id_text(&mut self) -> Option<IdText> {
        self.id_text
            .take()
            .map(|proof| *proof)
            .or_else(|| Some(IdText::Constant(self.value.as_ref()?.as_str()?.into())))
    }
}

fn entry(js: String, scalar: bool) -> Entry {
    Entry {
        js,
        scalar,
        ..Entry::default()
    }
}

/// A value the build knows, printed as its literal.
fn known(v: Value) -> Option<Entry> {
    let (scalar, option) = (
        !matches!(v, Value::Option(_)),
        matches!(v, Value::Option(_)),
    );
    Some(Entry {
        js: literal(&v)?,
        scalar,
        option,
        failure: false,
        startup_record: None,
        value: Some(v),
        ..Entry::default()
    })
}

fn concat_dimension(left: &Entry, right: &Entry) -> Option<Entry> {
    fn join<'a>(
        left: &'a Entry,
        right: &'a Entry,
        path: &mut BTreeMap<&'a str, bool>,
    ) -> Option<Entry> {
        let selected = |mut entry: &'a Entry| {
            while let Some((condition, yes, no)) = entry.choice.as_deref() {
                entry = match path.get(condition.as_str()) {
                    Some(true) => yes,
                    Some(false) => no,
                    None => break,
                };
            }
            entry
        };
        let (left, right) = (selected(left), selected(right));
        let choice = left.choice.as_deref().or(right.choice.as_deref());
        if let Some((condition, ..)) = choice {
            path.insert(condition, true);
            let yes = join(left, right, path);
            path.insert(condition, false);
            let no = join(left, right, path);
            path.remove(condition.as_str());
            let (yes, no) = (yes?, no?);
            let mut result = entry(format!("({condition}?{}:{})", yes.js, no.js), true);
            result.choice = Some(Box::new((condition.clone(), yes, no)));
            Some(result)
        } else {
            let left = left.value.as_ref()?.as_str()?;
            let right = right.value.as_ref()?.as_str()?;
            known(Value::str(&format!("{left}{right}")))
        }
    }
    join(left, right, &mut BTreeMap::new())
}

/// `form` with `{0}`, `{1}` and `{2}` replaced by the arguments, in one pass.
fn print(form: &str, args: &[Entry]) -> String {
    let mut out = String::new();
    let mut rest = form;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        match rest[at + 1..]
            .split_once('}')
            .and_then(|(n, after)| Some((args.get(n.parse::<usize>().ok()?)?, after)))
        {
            Some((arg, after)) => {
                out.push_str(&arg.js);
                rest = after;
            }
            None => {
                out.push('{');
                rest = &rest[at + 1..];
            }
        }
    }
    out + rest
}

/// A constant as script, where it has one.
fn literal(v: &Value) -> Option<String> {
    match v {
        Value::Number(n) if n.is_finite() => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Option(None) => Some("null".into()),
        Value::Option(Some(v)) if !matches!(**v, Value::Option(_)) => literal(v),
        v => v.as_str().map(quote),
    }
}

type Checked<T> = Result<T, String>;

/// Whether `f` answers an option.
fn optional_result(f: Stdlib) -> bool {
    matches!(
        f,
        Stdlib::First
            | Stdlib::At
            | Stdlib::ParseNumber
            | Stdlib::CalendarDiff
            | Stdlib::ElementFromPoint
    )
}

/// Code `code` as a script expression, or the statements of an action.
pub(crate) fn expr(plan: &Plan, code: Code) -> Checked<String> {
    lower(plan, code, &Scope::default())
}

pub(crate) fn startup(plan: &Plan, code: Code) -> Checked<String> {
    lower(
        plan,
        code,
        &Scope {
            startup: true,
            ..Scope::default()
        },
    )
}

/// Code `code` as script inside `scope`.
pub(crate) fn lower(plan: &Plan, code: Code, scope: &Scope) -> Checked<String> {
    lower_checked(plan, code, scope, None, &mut false, None).map(|v| v.js)
}

/// Continue past refused values while retaining the compiled result shape.
pub(crate) fn collect(plan: &Plan, code: Code, scope: &Scope) -> (String, Vec<String>) {
    let mut errors = vec![];
    let value = match lower_checked(plan, code, scope, Some(&mut errors), &mut false, None) {
        Ok(value) => value.js,
        Err(why) => {
            errors.push(why);
            "undefined".into()
        }
    };
    (value, errors)
}

pub(crate) fn constant(plan: &Plan, code: Code, scope: &Scope) -> Option<Value> {
    let mut scope = scope.clone();
    scope.alternatives = true;
    scope.finite_items = true;
    let lowered = lower_checked(plan, code, &scope, None, &mut false, None).ok()?;
    lowered.value
}

pub(crate) fn id_text(plan: &Plan, code: Code, scope: &Scope) -> Option<IdText> {
    let mut scope = scope.clone();
    scope.alternatives = true;
    scope.prove_id_text = true;
    scope.dimension_strings = false;
    scope.finite_items = false;
    lower_checked(plan, code, &scope, None, &mut false, None)
        .ok()?
        .id_text()
}

fn item_alternatives(plan: &Plan, scope: &Scope, depth: u64, item: &Entry) -> Option<Entry> {
    let region = plan.region(scope.frame_region(depth)?);
    let mut outer = scope.clone();
    outer.shift += depth as u32 + 1;
    let Value::List(items) = constant(plan, region.subject, &outer)? else {
        return None;
    };
    let mut values = items.iter().map(|v| known(v.clone()));
    let mut result = values.next()??;
    for value in values {
        let yes = value?;
        let condition = format!("({}==={})", item.js, yes.js);
        let mut choice = entry(format!("({condition}?{}:{})", yes.js, result.js), true);
        choice.choice = Some(Box::new((condition, yes, result)));
        result = choice;
    }
    Some(result)
}

/// Map only the result's finite leaves, leaving its conditions in their original scopes.
/// The flag records whether lowering emitted a potentially throwing helper.
pub(crate) fn finite(
    plan: &Plan,
    code: Code,
    scope: &Scope,
    map: &mut impl FnMut(&Value) -> Checked<String>,
) -> Checked<(String, bool)> {
    fn visit<'a>(
        value: &'a Entry,
        dimension: bool,
        path: &mut BTreeMap<&'a str, bool>,
        map: &mut impl FnMut(&Value) -> Checked<String>,
    ) -> Checked<String> {
        if let Some((condition, yes, no)) = value.choice.as_deref() {
            if dimension {
                if let Some(&test) = path.get(condition.as_str()) {
                    return visit(if test { yes } else { no }, dimension, path, map);
                }
                path.insert(condition, true);
            }
            let yes = visit(yes, dimension, path, map)?;
            if dimension {
                path.insert(condition, false);
            }
            let no = visit(no, dimension, path, map)?;
            path.remove(condition.as_str());
            Ok(format!("({condition}?{yes}:{no})"))
        } else if let Some(value) = &value.value {
            map(value)
        } else {
            Err("value needs finite constant alternatives; replace the unbounded result with literal arms".into())
        }
    }
    let mut scope = scope.clone();
    scope.alternatives = true;
    let mut traps = false;
    let value = lower_checked(plan, code, &scope, None, &mut traps, None)?;
    if scope.dimension_strings {
        let mut checked = BTreeMap::<String, String>::new();
        let js = visit(&value, true, &mut BTreeMap::new(), &mut |value| {
            let Some(text) = value.as_str() else {
                return map(value);
            };
            if let Some(css) = checked.get(text) {
                return Ok(css.clone());
            }
            let css = map(value)?;
            checked.insert(text.into(), css.clone());
            Ok(css)
        })?;
        Ok((js, traps))
    } else {
        Ok((visit(&value, false, &mut BTreeMap::new(), map)?, traps))
    }
}

struct Navigation<'a> {
    carried: u32,
    hints: &'a mut BTreeSet<String>,
    forwards: Option<bool>,
}

pub(crate) fn navigation_hints(
    plan: &Plan,
    code: Code,
    carried: u32,
    hints: &mut BTreeSet<String>,
) -> bool {
    let scope = Scope {
        alternatives: true,
        ..Scope::default()
    };
    let mut navigation = Navigation {
        carried,
        hints,
        forwards: None,
    };
    let mut errors = Vec::new();
    let result = lower_checked(
        plan,
        code,
        &scope,
        Some(&mut errors),
        &mut false,
        Some(&mut navigation),
    );
    result.is_ok() && errors.is_empty() && navigation.forwards == Some(true)
}

fn hint_values(entry: &Entry, hints: &mut BTreeSet<String>) {
    if let Some((_, yes, no)) = entry.choice.as_deref() {
        hint_values(yes, hints);
        hint_values(no, hints);
    } else if let Some(address) = entry.value.as_ref().and_then(Value::as_str) {
        hints.insert(address.into());
    }
}

// Function arguments and lexical values are strict, kept values. A use inside
// a callback is repeated even when it occurs only once in the bytecode.
fn reused(ops: &[exact_runner::vm::Instruction], id: usize) -> bool {
    let (mut depth, mut reads) = (0, 0);
    let mut callbacks = Vec::new();
    for i in ops {
        callbacks.retain(|end| *end > i.pc);
        match i.op {
            Opcode::BindLocal => depth += 1,
            Opcode::DropLocal if depth == 0 => break,
            Opcode::DropLocal => depth -= 1,
            Opcode::Map | Opcode::Filter => callbacks.push(i.args[0] as usize),
            Opcode::LoadLocal if i.args[0] as usize == id => {
                reads += 1;
                if reads > 1 || !callbacks.is_empty() {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn lower_checked(
    plan: &Plan,
    code: Code,
    scope: &Scope,
    mut errors: Option<&mut Vec<String>>,
    traps: &mut bool,
    mut navigation: Option<&mut Navigation<'_>>,
) -> Checked<Entry> {
    let (mut stack, mut locals, mut choices) = (Vec::<Entry>::new(), Vec::<Entry>::new(), vec![]);
    let mut statements = String::new();
    // Conditionals awaiting their join, innermost last, with the callbacks open at each.
    type Join = (usize, usize, Entry, Option<Entry>, String, usize, usize);
    let mut joins: Vec<Join> = vec![];
    // Open callbacks remember the caller's stack and the start of their statements.
    let mut callbacks: Vec<(usize, Vec<Entry>, String, bool, usize)> = vec![];
    let (reached, joined) = (slots(plan), crate::routes::joined(plan));
    let transactional = scope.turns || transactional(plan);
    let pop = |s: &mut Vec<Entry>| s.pop().ok_or("resource expression stack".to_string());
    let ops = instructions(plan.code(code))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{e:?}"))?;
    let prove_id_text = scope.prove_id_text
        || ops.iter().any(|i| {
            i.op == Opcode::Command && plan.str(exact_plan::StrId(i.args[0] as u32)) == "showModal"
        });
    for (at, i) in ops.iter().enumerate() {
        loop {
            if joins
                .last()
                .is_some_and(|j| j.0 == i.pc && j.1 == callbacks.len())
            {
                let (_, _, test, yes, yes_statements, prefix, base) = joins.pop().unwrap();
                let condition = test.js;
                let no_statements = statements.split_off(prefix);
                match yes {
                    Some(yes) => {
                        if stack.len() != base + 1 {
                            return Err("resource branch result shape".into());
                        }
                        let no = pop(&mut stack)?;
                        let pure = yes_statements.is_empty() && no_statements.is_empty();
                        let js = if pure {
                            format!("({condition}?{}:{})", yes.js, no.js)
                        } else {
                            format!("(()=>{{if({condition}){{{yes_statements}return {};}}else{{{no_statements}return {};}}}})()",yes.js,no.js)
                        };
                        let mut result = entry(js, yes.scalar && no.scalar);
                        result.startup_record = yes.startup_record.or(no.startup_record);
                        result.carried = yes.carried && no.carried;
                        result.forwards = yes.forwards && no.forwards;
                        if pure {
                            result =
                                match (scope.finite_items || scope.dimension_strings, test.value) {
                                    (true, Some(Value::Bool(true))) => yes,
                                    (true, Some(Value::Bool(false))) => no,
                                    _ => {
                                        let choice = match test.negates {
                                            Some(positive) => (positive, no, yes),
                                            None => (condition, yes, no),
                                        };
                                        result.choice = Some(Box::new(choice));
                                        result
                                    }
                                };
                        }
                        stack.push(result);
                    }
                    None => {
                        if stack.len() != base {
                            return Err("resource statement branch leaves a value".into());
                        }
                        statements.push_str(&format!(
                            "if({condition}){{{yes_statements}}}else{{{no_statements}}}"
                        ));
                    }
                }
            } else if callbacks.last().is_some_and(|c| c.0 == i.pc) {
                let (_, caller, list, filter, start) = callbacks.pop().unwrap();
                let body = pop(&mut stack)?;
                let at = locals.len() - 2;
                if !stack.is_empty() {
                    return Err("callback result".into());
                }
                locals.truncate(at);
                stack = caller;
                let method = if filter { "filter" } else { "map" };
                let result = if statements.len() == start {
                    format!("{list}.{method}((a{at},a{})=>{})", at + 1, body.js)
                } else {
                    let effects = statements.split_off(start);
                    let result = format!("callback{}", i.pc);
                    // An effectful callback runs once even if its result is discarded.
                    statements.push_str(&format!(
                        "const {result}={list}.{method}((a{at},a{})=>{{{effects}return {};}});",
                        at + 1,
                        body.js
                    ));
                    result
                };
                stack.push(entry(result, false));
            } else {
                break;
            }
        }
        let id = i.args[0] as u32;
        let state = || reached.binary_search(&id).map_err(|_| "unreached state");
        let unlowered = || format!("resource {:?} lowering", i.op);
        let frame = scope.frame(i.args[0]);
        let typed =
            |ty: Option<TypesId>| ty.is_some_and(|t| plan.type_(t).kind == TypeKind::Option);
        let next = (|| -> Checked<Option<Entry>> {
            Ok(match i.op {
                Opcode::Str => known(Value::str(plan.str(exact_plan::StrId(id)))),
                Opcode::Number => known(Value::Number(i.number)),
                Opcode::Bool => known(Value::Bool(id != 0)),
                Opcode::Unit => Some(entry("undefined".into(), true)),
                Opcode::BindLocal => {
                    let mut value = pop(&mut stack)?;
                    if !scope.alternatives
                        && value.value.is_none()
                        && !value
                            .js
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "_.[]".contains(c))
                        && reused(&ops[at + 1..], locals.len())
                    {
                        let name = format!("l{}", locals.len());
                        value.binding = Some((value.js, statements.len()));
                        value.js = name;
                    }
                    locals.push(value);
                    None
                }
                Opcode::DropLocal => {
                    let local = locals.pop().ok_or("resource local")?;
                    if let Some((argument, start)) = local.binding {
                        if let Some(body) = stack.last_mut() {
                            body.js = format!("(({})=>{})({argument})", local.js, body.js);
                        } else {
                            let body = statements.split_off(start);
                            statements
                                .push_str(&format!("{{const {}={argument};{body}}}", local.js));
                        }
                    }
                    None
                }
                Opcode::LoadLocal => {
                    let mut value = locals.get(id as usize).ok_or("resource local")?.clone();
                    if scope.root_background && !value.option {
                        if let Some(slot) = value.slot.take() {
                            value.value = crate::option_color::payload(plan, slot)?.map(Value::str);
                        }
                    }
                    Some(value)
                }
                Opcode::JumpIfFalse => {
                    let condition = pop(&mut stack)?;
                    choices.push((
                        condition,
                        locals.clone(),
                        stack.clone(),
                        statements.len(),
                        stack.len(),
                    ));
                    None
                }
                Opcode::JumpIfNone => {
                    let top = &stack.last().ok_or("option match")?.js;
                    choices.push((
                        entry(format!("({top}!==null)"), true),
                        locals.clone(),
                        stack.clone(),
                        statements.len(),
                        stack.len() - 1,
                    ));
                    None
                }
                Opcode::Unwrap => {
                    let mut value = pop(&mut stack)?;
                    value.option = false;
                    value.value = None;
                    Some(value)
                }
                Opcode::Pop => pop(&mut stack).map(|_| None)?,
                Opcode::Jump => {
                    let (condition, saved, saved_stack, prefix, base) =
                        choices.pop().ok_or("resource branch")?;
                    let yes = match stack.len().checked_sub(base) {
                        Some(0) => None,
                        Some(1) => Some(pop(&mut stack)?),
                        _ => return Err("resource branch stack shape".into()),
                    };
                    let yes_statements = statements.split_off(prefix);
                    joins.push((
                        id as usize,
                        callbacks.len(),
                        condition,
                        yes,
                        yes_statements,
                        prefix,
                        base,
                    ));
                    (locals, stack) = (saved, saved_stack);
                    None
                }
                Opcode::Map | Opcode::Filter => {
                    let (list, at) = (pop(&mut stack)?.js, locals.len());
                    locals.push(entry(format!("a{at}"), false));
                    locals.push(entry(format!("a{}", at + 1), true));
                    let filter = i.op == Opcode::Filter;
                    callbacks.push((
                        id as usize,
                        std::mem::take(&mut stack),
                        list,
                        filter,
                        statements.len(),
                    ));
                    None
                }
                Opcode::LoadSlot if plan.router.is_some_and(|r| r.0 == id) => {
                    let name = if scope.startup { "undefined" } else { "nav" };
                    Some(Entry {
                        startup_record: scope.startup.then_some(StartupRecord::Router),
                        ..entry(name.into(), false)
                    })
                }
                Opcode::LoadSlot => {
                    if scope.dimension_strings && crate::bindings::fixed_slot(plan, id) {
                        let init = plan.slots[id as usize].init;
                        if let Some(value) = constant(plan, init, &Scope::default()).and_then(known)
                        {
                            return Ok(Some(value));
                        }
                    }
                    let option = typed(plan.slots.get(id as usize).map(|s| s.ty));
                    Some(Entry {
                        option,
                        slot: option.then_some(id),
                        ..entry(scope.slot(plan, id, state()?), false)
                    })
                }
                Opcode::LoadDerive if plan.facts.derive_cache.get() && !scope.alternatives => {
                    Some(Entry {
                        option: typed(Some(plan.derives[id as usize].ty)),
                        ..entry(crate::derive::call(plan, id, scope)?, false)
                    })
                }
                Opcode::LoadDerive => {
                    let d = &plan.derives[id as usize];
                    let mut value = lower_checked(
                        plan,
                        d.body,
                        &scope.owner(plan, d.owner)?,
                        errors.as_deref_mut(),
                        traps,
                        None,
                    )?;
                    if !scope.startup && guarded(plan, None) {
                        let t = plan.type_(d.ty);
                        let ty = t
                            .elem
                            .filter(|_| t.kind == TypeKind::Option)
                            .unwrap_or(d.ty);
                        *traps |= plan.type_(ty).kind == TypeKind::Number;
                        plan.facts.expr_finite.set(true);
                        value.js = format!("finite({},{})", value.js, quote(plan.str(d.name)));
                    }
                    if plan.facts.development {
                        value.js = format!(
                            "($work.derives[{id}]=($work.derives[{id}]||0)+1,{})",
                            value.js
                        );
                    }
                    value.option = typed(Some(d.ty));
                    Some(value)
                }
                Opcode::None => Some(Entry {
                    option: true,
                    value: scope.finite_items.then_some(Value::NONE),
                    ..entry("null".into(), false)
                }),
                Opcode::Some => {
                    let value = pop(&mut stack)?;
                    if value.option {
                        return Err("nested option needs a record around its inner option".into());
                    }
                    Some(Entry {
                        option: true,
                        value: scope
                            .finite_items
                            .then(|| value.value.map(Value::some))
                            .flatten(),
                        ..value
                    })
                }
                Opcode::List | Opcode::Record => {
                    let n = match i.op {
                        Opcode::List => id as usize,
                        _ => plan.type_(TypesId(id)).fields.len as usize,
                    };
                    let values = stack.split_off(stack.len().checked_sub(n).ok_or("list items")?);
                    let items: Vec<_> = values.iter().map(|v| v.js.as_str()).collect();
                    let mut list = entry(format!("[{}]", items.join(",")), false);
                    if scope.finite_items && i.op == Opcode::List {
                        list.value = values
                            .into_iter()
                            .map(|v| v.value)
                            .collect::<Option<Vec<_>>>()
                            .map(Value::list);
                    }
                    Some(list)
                }
                Opcode::PendingMutation => Some(entry(format!("mutations[{id}].pending"), true)),
                Opcode::FailedMutation => {
                    Some(entry(format!("(mutations[{id}].failure!==null)"), true))
                }
                Opcode::FailureMutation => Some(entry(format!("mutations[{id}].failure"), false)),
                Opcode::Send => {
                    let n = stack
                        .len()
                        .checked_sub(i.args[2] as usize)
                        .ok_or("send arguments")?;
                    let args: Vec<_> = stack.split_off(n).into_iter().map(|a| a.js).collect();
                    let name = plan.str(exact_plan::StrId(i.args[1] as u32));
                    let source = plan
                        .fetches
                        .iter()
                        .position(|f| plan.str(plan.sources[f.source.0 as usize].name) == name)
                        .ok_or("mutation needs a declared source")?;
                    statements.push_str(&format!("send({id},{source},[{}]);", args.join(",")));
                    None
                }
                Opcode::LoadResource => Some(entry(format!("resources[{id}].value"), false)),
                Opcode::PendingResource => Some(entry(format!("resources[{id}].pending"), true)),
                Opcode::FailedResource => Some(entry(format!("resources[{id}].failed"), true)),
                Opcode::FailureResource => {
                    let js = format!("resources[{id}].failure");
                    Some(Entry {
                        failure: true,
                        option: true,
                        ..entry(js, false)
                    })
                }
                Opcode::LoadItem => {
                    scope.record_outer_item_read(plan, i.args[0]);
                    let js = scope.item(u64::from(id), joined).ok_or_else(unlowered)?;
                    let item = entry(js, false);
                    Some(if scope.finite_items {
                        item_alternatives(plan, scope, i.args[0], &item).unwrap_or(item)
                    } else {
                        item
                    })
                }
                Opcode::LoadIndex if joined => {
                    Some(entry(format!("indices[{}]", id + scope.shift), true))
                }
                Opcode::LoadIndex => Some(entry(
                    frame.and_then(|f| f.1.clone()).ok_or_else(unlowered)?,
                    true,
                )),
                Opcode::LoadParam => Some(Entry {
                    carried: navigation.as_ref().is_some_and(|nav| nav.carried == id),
                    id_text: prove_id_text
                        .then(|| {
                            let arg = scope.command_args?.iter().nth(id as usize)?;
                            let proof = Plan::new(plan);
                            id_text(&proof, plan.arg(arg).expr, scope).map(Box::new)
                        })
                        .flatten(),
                    ..entry(format!("p{id}"), false)
                }),
                Opcode::LoadBound if id == 0 && frame.is_none() && !plan.mutations.is_empty() => {
                    Some(entry("v".into(), false))
                }
                Opcode::LoadBound => {
                    scope.record_outer_item_read(plan, i.args[0]);
                    let (name, _, failure, _) =
                        frame.filter(|f| f.0.is_some()).ok_or_else(unlowered)?;
                    Some(Entry {
                        failure: *failure,
                        ..entry(
                            if joined && (scope.flat || scope.shift > 0 || id > 0) {
                                format!("items[{}]", id + scope.shift)
                            } else {
                                name.clone().unwrap()
                            },
                            false,
                        )
                    })
                }
                Opcode::Eq | Opcode::Ne => {
                    let (b, a) = (pop(&mut stack)?, pop(&mut stack)?);
                    if [a.startup_record, b.startup_record].contains(&Some(StartupRecord::Router)) {
                        return Err("Startup reads use the router only through top".into());
                    }
                    let not = if i.op == Opcode::Ne { "!" } else { "" };
                    Some(entry(
                        if plan.mutations.is_empty() && (a.scalar || b.scalar) {
                            let op = if i.op == Opcode::Ne { "!==" } else { "===" };
                            format!("({}{op}{})", a.js, b.js)
                        } else {
                            Helper::Equal.require(plan);
                            format!("({not}equal({},{}))", a.js, b.js)
                        },
                        true,
                    ))
                }
                Opcode::Add
                | Opcode::Concat
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Rem
                | Opcode::Lt
                | Opcode::Le
                | Opcode::Gt
                | Opcode::Ge
                | Opcode::Neg
                | Opcode::Not => {
                    let Disposition::Lowered(form) = opcode(i.op) else {
                        unreachable!()
                    };
                    let n = if matches!(i.op, Opcode::Neg | Opcode::Not) {
                        1
                    } else {
                        2
                    };
                    let mut args = stack.split_off(stack.len().checked_sub(n).ok_or("operands")?);
                    let dimension = scope.dimension_strings && i.op == Opcode::Concat;
                    Some(if dimension {
                        concat_dimension(&args[0], &args[1])
                            .unwrap_or_else(|| entry(print(form, &args), true))
                    } else if scope.dimension_strings && i.op == Opcode::Not {
                        match &args[0].negates {
                            Some(positive) => entry(positive.clone(), true),
                            None => Entry {
                                negates: Some(args[0].js.clone()),
                                ..entry(print(form, &args), true)
                            },
                        }
                    } else {
                        let mut value = entry(print(form, &args), true);
                        if prove_id_text && i.op == Opcode::Concat {
                            let right = args[1].id_text();
                            value.id_text =
                                Some(Box::new(IdText::concat(args[0].id_text(), right)));
                        }
                        value
                    })
                }
                Opcode::Field => {
                    let record = pop(&mut stack)?;
                    if record.startup_record.is_some_and(|kind| {
                        kind != StartupRecord::Entry || !matches!(id, 1 | 2 | 4)
                    }) {
                        return Err(
                            "Startup reads can use only the route name, URL and path parameters"
                                .into(),
                        );
                    }
                    if record.failure && id != 0 && plan.mutations.is_empty() {
                        return Err(
                        "resource failure projection beyond code: its message is the host's text"
                            .into(),
                    );
                    }
                    Some(Entry {
                        projection: Some((record.js.clone(), id)),
                        ..entry(format!("{}[{id}]", record.js), false)
                    })
                }
                Opcode::Call if scope.timer_clock && id == Stdlib::PerformanceNow as u32 => {
                    Some(entry("$clockAt".into(), true))
                }
                Opcode::Call if scope.startup && id == Stdlib::Top as u32 => {
                    if pop(&mut stack)?.startup_record != Some(StartupRecord::Router) {
                        return Err("Startup top needs the declared router".into());
                    }
                    Some(Entry {
                        startup_record: Some(StartupRecord::Entry),
                        ..entry("routeTop()".into(), false)
                    })
                }
                Opcode::Call => {
                    let mut forwards = false;
                    if let Some(nav) = navigation.as_mut() {
                        if let Some(
                            f @ (Stdlib::Go | Stdlib::Push | Stdlib::Replace | Stdlib::Open),
                        ) = Stdlib::from_wire(id as u8)
                        {
                            if let Some(address) = stack.last() {
                                hint_values(address, nav.hints);
                                forwards =
                                    address.carried && matches!(f, Stdlib::Go | Stdlib::Push);
                            }
                        }
                    }
                    Some(Entry {
                        forwards,
                        ..call(plan, &mut stack, id, traps)?
                    })
                }
                Opcode::Refresh => {
                    let effect = match (transactional, guarded(plan, None)) {
                        (true, _) => format!("forced.add({id});"),
                        _ if !statements.is_empty() => {
                            return Err("resource action has several effects".into())
                        }
                        (false, true) => format!("refresh({id},true);"),
                        (false, false) => format!("ask({id},true);"),
                    };
                    statements.push_str(&effect);
                    None
                }
                Opcode::StoreSlot if plan.router.is_some_and(|r| r.0 == id) => {
                    let value = pop(&mut stack)?;
                    if let Some(nav) = navigation.as_mut() {
                        nav.forwards = Some(
                            nav.forwards.is_none()
                                && value.forwards
                                && callbacks.is_empty()
                                && choices.is_empty()
                                && joins.is_empty(),
                        );
                    }
                    statements.push_str(&format!("nav={};", value.js));
                    None
                }
                Opcode::StoreSlot => {
                    let slot = &plan.slots[id as usize];
                    let value = crate::list_maximum::write(
                        plan,
                        slot.ty,
                        pop(&mut stack)?.js,
                        plan.str(slot.name),
                    );
                    let value = match guarded(plan, None) {
                        true => {
                            plan.facts.expr_finite.set(true);
                            let name = plan.str(plan.slots[id as usize].name);
                            format!("finite({value},{})", quote(name))
                        }
                        false => value,
                    };
                    if !transactional && !statements.is_empty() {
                        return Err("resource action has several writes".into());
                    }
                    statements.push_str(&match transactional {
                        _ if scope.instances && plan.slots[id as usize].owner.is_some() => {
                            format!("routeWrite({},k,{value});", state()?)
                        }
                        false => format!("s{}={value};", state()?),
                        true => format!("write({},{value});", state()?),
                    });
                    None
                }
                Opcode::Return => None,
                Opcode::Command => {
                    let count = i.args[1] as usize;
                    let command = plan.str(exact_plan::StrId(id));
                    let args = stack
                        .split_off(stack.len().checked_sub(count).ok_or("command arguments")?)
                        .into_iter()
                        .map(|mut value| {
                            if command == "showModal" {
                                if let Some(IdText::Constant(text)) =
                                    value.id_text.take().map(|proof| *proof)
                                {
                                    return quote(&text);
                                }
                            }
                            value.js
                        })
                        .collect::<Vec<_>>();
                    statements.push_str(&crate::commands::lower(plan, command, &args)?);
                    None
                }
                Opcode::NativeProps if errors.is_some() => {
                    stack.truncate(
                        stack
                            .len()
                            .checked_sub(id as usize * 2)
                            .ok_or("refused operation arguments")?,
                    );
                    errors.as_mut().unwrap().push(unlowered());
                    Some(entry("undefined".into(), true))
                }
                _ => return Err(unlowered()),
            })
        })();
        let next = match next {
            Ok(next) => next,
            Err(e) => match errors.as_mut() {
                None => return Err(e),
                Some(errors) => {
                    errors.push(e);
                    match i.op {
                        Opcode::StoreSlot | Opcode::Refresh | Opcode::Send | Opcode::Command => {
                            statements.push(';');
                            None
                        }
                        _ => Some(Entry {
                            option: i.op == Opcode::Some
                                || i.op == Opcode::Call
                                    && Stdlib::from_wire(id as u8).is_some_and(optional_result),
                            ..entry("undefined".into(), false)
                        }),
                    }
                }
            },
        };
        if let Some(next) = next {
            stack.push(next);
        } else if matches!(i.op, Opcode::Str | Opcode::Number | Opcode::Bool) {
            return Err(unlowered());
        }
    }
    match (statements.is_empty(), stack.len()) {
        (true, 0)
            if plan.actions.iter().any(|a| a.body == code)
                && instructions(plan.code(code)).all(|i| {
                    i.is_ok_and(|i| {
                        matches!(
                            i.op,
                            Opcode::Bool
                                | Opcode::Number
                                | Opcode::Str
                                | Opcode::Unit
                                | Opcode::BindLocal
                                | Opcode::LoadLocal
                                | Opcode::DropLocal
                                | Opcode::Pop
                                | Opcode::Return
                        )
                    })
                }) =>
        {
            Ok(entry(String::new(), false))
        }
        (true, 1) => Ok(stack.pop().unwrap()),
        (false, 0) => Ok(entry(statements, false)),
        _ => Err("resource expression result".into()),
    }
}

/// A standard call, folded where its arguments are constant, else printed by its disposition.
fn call(plan: &Plan, stack: &mut Vec<Entry>, id: u32, traps: &mut bool) -> Checked<Entry> {
    let f = Stdlib::from_wire(id as u8).ok_or("resource standard function")?;
    let args = stack.split_off(stack.len().checked_sub(f.arity()).ok_or("call arguments")?);
    let constant: Option<Vec<Value>> = args.iter().map(|a| a.value.clone()).collect();
    let folded = constant
        .filter(|_| f.arity() > 0 && f != Stdlib::PerformanceNow)
        .and_then(|args| exact_runner::stdlib::call(f, &args, 0., plan, None, None, None).ok());
    if let Some(folded) = folded.and_then(known) {
        return Ok(folded);
    }
    if f == Stdlib::ParseNumber {
        if let Some((row, index)) = &args[0].projection {
            Helper::Parsed.require(plan);
            return Ok(Entry {
                option: true,
                ..entry(format!("$parsed({row},{index})"), false)
            });
        }
    }
    if f.localized() && args.last().and_then(|a| a.value.as_ref()?.as_str()) != Some("") {
        return Err(format!(
            "resource standard function:{f:?} in a format locale's table"
        ));
    }
    let scalarless = [".value", ".failure"]
        .iter()
        .any(|s| args.first().is_some_and(|arg| arg.js.ends_with(s)));
    let lists = [
        Stdlib::Concat,
        Stdlib::Flat,
        Stdlib::Slice,
        Stdlib::Split,
        Stdlib::Range,
        Stdlib::SortBy,
    ];
    match function(f) {
        Disposition::Lowered(_) if f == Stdlib::ToString && (args[0].js == "v" || scalarless) => {
            Err("resource text needs a scalar projection".into())
        }
        Disposition::Lowered(form) => {
            let helper = match f {
                Stdlib::Slice => Some(Helper::Slice),
                Stdlib::ParseNumber => Some(Helper::Number),
                Stdlib::ToFixed => Some(Helper::Fixed),
                Stdlib::Range => Some(Helper::Range),
                Stdlib::FormatTime => Some(Helper::Time),
                Stdlib::SortBy => Some(Helper::Sort),
                _ => None,
            };
            if let Some(helper) = helper {
                *traps |= matches!(helper, Helper::Range);
                helper.require(plan);
            }
            let option = optional_result(f);
            Ok(Entry {
                option,
                ..entry(print(form, &args), !option && !lists.contains(&f))
            })
        }
        Disposition::Elsewhere(_) if plan.router.is_some() && f != Stdlib::PerformanceNow => {
            let mut args = args.into_iter().map(|a| a.js).collect();
            Ok(entry(crate::routes::call(plan, f, &mut args)?, false))
        }
        _ => Err(format!("resource standard function:{f:?}")),
    }
}
