//! The launch set (LLP 1162.000 D3): one row for each root declared-source `GET` whose gate
//! and arguments the launch URL decides, derived from the plan alone, so a host can send it
//! before `Open` asks. Any other resource derives no row and names why; none derives a wrong
//! one. Every item is generic or `#[inline]`, so a product that never derives a set compiles
//! none of it.

use crate::{
    bytes::Reader, FetchesRow, Opcode as O, Operand, Plan, Stdlib, StrId, ThemeRow, Value,
};
use std::collections::{BTreeMap, BTreeSet};

/// What a launch URL decides: a literal, the top route entry's name, one of its path or
/// query parameters, or a test over those.
#[derive(Clone, Debug, PartialEq)]
pub enum Launch<V = Value> {
    /// A literal.
    Literal(V),
    /// The top route entry's name.
    RouteName,
    /// The top entry's path parameter at this place of the route table's parameter record
    /// (`exact_route::Table::param_names`); unbound, it is empty.
    Param(u16),
    /// The top entry's query parameter of this name, as `searchParam` reads it.
    Query(String),
    /// Whether the two are equal.
    Eq(Box<Launch<V>>, Box<Launch<V>>),
    /// The negation of a boolean.
    Not(Box<Launch<V>>),
    /// The second when the first holds, else the third.
    If(Box<Launch<V>>, Box<Launch<V>>, Box<Launch<V>>),
}

/// One request `Open` makes at every launch URL whose top route entry opens `gate`.
#[derive(Clone, Debug, PartialEq)]
pub struct LaunchRow<S = String> {
    /// The resource that asks it, which is the issued request's target.
    pub resource: S,
    /// The declared source.
    pub source: S,
    /// `GET`.
    pub method: S,
    /// The RFC 6570 level-1 template over the parameters `args` names.
    pub url: S,
    /// The literal origin, which is the request's grant.
    pub origin: S,
    /// The headers it sends, none templated, `Accept` included.
    pub headers: Vec<(S, S)>,
    /// A boolean over the launch URL; true for a resource with no `when`.
    pub gate: Launch,
    /// Each source parameter's name and its argument: a literal, the route name, a path or
    /// query parameter, or a branch on the URL between two of one kind.
    pub args: Vec<(S, Launch)>,
}

/// A plan's launch set: at most [`LAUNCH_ROWS`] rows, and each resource that derives none
/// with why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaunchSet<S = String> {
    /// The rows.
    pub rows: Vec<LaunchRow<S>>,
    /// Each resource that derives no row, why, and its gate when the gate was decided and
    /// something else refused, so a host can answer whether a route reads it at start.
    pub refused: Vec<(S, &'static str, Option<Launch>)>,
    /// The cost law's count: resources visited, instructions read, term nodes built,
    /// declared sources' names, headers and Forma tokens' names read, and rows built.
    pub visits: [u32; 7],
}

/// The most rows a set holds: a plan that would derive more derives none.
pub const LAUNCH_ROWS: usize = 8;

/// The plan as the derivation reads it. Each declared source's name, each header and each
/// Forma token's name is read here and counted as it is read, so a scan added to the
/// derivation is counted.
pub struct Reads<'p> {
    /// The plan.
    pub plan: &'p Plan,
    visits: [u32; 7],
}

impl<'p> Reads<'p> {
    /// The name of `f`'s source.
    #[inline]
    pub fn source(&mut self, f: &FetchesRow) -> &'p str {
        self.visits[3] += 1;
        self.plan.str(self.plan.sources[f.source.0 as usize].name)
    }

    /// `f`'s headers, each as `(name, value)`.
    #[inline]
    pub fn headers(&mut self, f: &FetchesRow) -> Vec<(&'p str, &'p str)> {
        self.visits[4] += f.headers.len;
        self.plan.fetch_parts(f.headers).collect()
    }

    /// The name of token `t`.
    #[inline]
    pub fn token(&mut self, t: &ThemeRow) -> StrId {
        self.visits[5] += 1;
        t.name
    }
}

/// How the derivation finds a resource's declared source and tells a Forma token's name.
pub trait Lookup<'p> {
    /// The declared row `Open` asks source `name` by: the first of that name.
    fn source(&mut self, reads: &mut Reads<'p>, name: &str) -> Option<&'p FetchesRow>;
    /// Whether `s` names a Forma token.
    fn token(&mut self, reads: &mut Reads<'p>, s: StrId) -> bool;
}

/// Each declared source by name and each Forma token's name, each read once.
pub struct Index<'p>(BTreeMap<&'p str, &'p FetchesRow>, BTreeSet<StrId>);

impl<'p> Index<'p> {
    /// The index of the plan `reads` reads.
    #[inline]
    pub fn new(reads: &mut Reads<'p>) -> Self {
        let (plan, mut sources) = (reads.plan, BTreeMap::new());
        for f in &plan.fetches {
            sources.entry(reads.source(f)).or_insert(f);
        }
        Self(sources, plan.theme.iter().map(|t| reads.token(t)).collect())
    }
}

impl<'p> Lookup<'p> for Index<'p> {
    #[inline]
    fn source(&mut self, _: &mut Reads<'p>, name: &str) -> Option<&'p FetchesRow> {
        self.0.get(name).copied()
    }

    #[inline]
    fn token(&mut self, _: &mut Reads<'p>, s: StrId) -> bool {
        self.1.contains(&s)
    }
}

/// A value while a gate or an argument is read. The top entry's fields are at the places
/// the runner checks its router against (`id, name, url, tab, params, fragment`).
#[derive(Clone)]
enum Abs<V = Value> {
    Router,
    Entry,
    Params,
    Term(Launch<V>),
}

impl<S: for<'a> From<&'a str>> LaunchSet<S> {
    /// The launch set of `plan`, in one pass over its resources.
    pub fn derive(plan: &Plan) -> Self {
        Self::derive_by(plan, Index::new)
    }

    /// The launch set of `plan`, finding sources and tokens through the lookup `lookup` makes.
    pub fn derive_by<'p, L: Lookup<'p>>(
        plan: &'p Plan,
        lookup: impl FnOnce(&mut Reads<'p>) -> L,
    ) -> Self {
        let (mut rows, mut refused, mut over) = (Vec::<LaunchRow<S>>::new(), vec![], vec![]);
        let mut reads = Reads {
            plan,
            visits: [0; 7],
        };
        let mut lookup = lookup(&mut reads);
        let (mut asks, mut placeholder) = (BTreeMap::new(), vec![false; plan.resources.len()]);
        for r in &plan.resources {
            *asks.entry(r.source).or_insert(0) += 1;
            if let Some(p) = r.placeholder {
                placeholder[p.0 as usize] = true;
            }
        }
        for (r, placeholder) in plan.resources.iter().zip(placeholder) {
            reads.visits[0] += 1;
            let name = plan.str(r.name);
            let fetch = lookup.source(&mut reads, plan.str(r.source));
            // The gate is read first, so that a refusal keeps it; `read` bounds both.
            let limit = [reads.visits[1] + 1024, reads.visits[2] + 256];
            // A resource with no `when` is gated on `true`, a node of its row.
            reads.visits[2] += u32::from(r.gate.len == 0);
            let gate = (r.gate.iter().next()).map_or(Ok(Launch::Literal(Value::Bool(true))), |g| {
                decided(plan.arg(g).expr, (&mut reads, &mut lookup, limit))
            });
            let why = match fetch {
                _ if !r.each.is_empty() || placeholder => "not a root resource",
                _ if r.initial.len > 0 => "answered at build",
                None => "not a declared source",
                Some(f) if plan.str(f.method) != "GET" => "not a GET",
                Some(f) if !plan.str(f.body).is_empty() => "sends a body",
                _ if asks[&r.source] > 1 => "another resource asks its source",
                Some(f) => match (reads.headers(f), &mut lookup) {
                    (parts, _) if parts.iter().any(|(_, v)| v.contains("{secret:")) => {
                        "names a secret"
                    }
                    (parts, _) if parts.iter().any(|(_, v)| v.contains('{')) => {
                        "a templated header"
                    }
                    (parts, lookup) => match read(r, &gate, (&mut reads, lookup, limit)) {
                        Err(why) => why,
                        // The ninth row discards the set; none is built past it.
                        Ok((gate, _)) if rows.len() == LAUNCH_ROWS || !over.is_empty() => {
                            over.extend(rows.drain(..).map(|w| (w.resource, w.gate)));
                            over.push((name.into(), gate));
                            continue;
                        }
                        Ok((gate, args)) => {
                            let text = |id| S::from(plan.str(id));
                            let names = plan.fetch_parts(f.params).map(|(n, _)| S::from(n));
                            let accept =
                                parts.iter().any(|(n, _)| n.eq_ignore_ascii_case("accept"));
                            let default = (!accept).then_some(("Accept", "application/json"));
                            reads.visits[6] += 1;
                            rows.push(LaunchRow {
                                resource: name.into(),
                                source: text(r.source),
                                method: text(f.method),
                                url: text(f.url),
                                origin: text(f.origin),
                                headers: (parts.into_iter().chain(default))
                                    .map(|(n, v)| (n.into(), v.into()))
                                    .collect(),
                                gate,
                                args: names.zip(args).collect(),
                            });
                            continue;
                        }
                    },
                },
            };
            refused.push((name.into(), why, gate.ok()));
        }
        refused.extend(
            over.into_iter()
                .map(|(n, g)| (n, "over the launch set's cap", Some(g))),
        );
        let visits = reads.visits;
        Self {
            rows,
            refused,
            visits,
        }
    }
}

/// A root resource's arguments as what the launch URL decides, beside its gate, within the
/// resource's `limit`: so a fork per branch stays linear in its code, and a local read twice
/// per application cannot double its term past 256 nodes.
fn read<'p, L: Lookup<'p>>(
    r: &crate::ResourcesRow,
    gate: &Result<Launch, &'static str>,
    (reads, lookup, limit): (&mut Reads<'p>, &mut L, [u32; 2]),
) -> Result<(Launch, Vec<Launch>), &'static str> {
    let gate = gate.clone()?;
    let args = (r.args.iter())
        .map(|a| decided(reads.plan.arg(a).expr, (reads, &mut *lookup, limit)))
        .collect::<Result<Vec<_>, _>>()?;
    // An argument names a value, or chooses between two of one kind.
    fn named(a: &Launch) -> Result<(), &'static str> {
        match a {
            Launch::If(..) if kind(a).is_none() => Err("a branch whose ways are of two kinds"),
            Launch::If(_, a, b) => named(a).and(named(b)),
            Launch::Eq(..) | Launch::Not(_) => Err("an argument the launch URL does not name"),
            _ => Ok(()),
        }
    }
    match gate {
        Launch::Literal(Value::Bool(false)) => Err("never asked at launch"),
        _ => args.iter().try_for_each(named).map(|_| (gate, args)),
    }
}

/// What the launch URL decides of `code`.
fn decided<'p, L: Lookup<'p>>(
    code: crate::Code,
    at: (&mut Reads<'p>, &mut L, [u32; 2]),
) -> Result<Launch, &'static str> {
    match body(code, 0, vec![], vec![], at)? {
        Abs::Term(t) => Ok(t),
        _ => Err("computed"),
    }
}

/// The value of `code` from `pc`, given its stack and locals; a branch on what the launch URL
/// decides reads both ways. Anything else refuses, named.
fn body<'p, L: Lookup<'p>>(
    code: crate::Code,
    mut pc: usize,
    mut stack: Vec<Abs>,
    mut locals: Vec<Abs>,
    (reads, lookup, limit): (&mut Reads<'p>, &mut L, [u32; 2]),
) -> Result<Abs, &'static str> {
    let (plan, bytes) = (reads.plan, reads.plan.code(code));
    loop {
        reads.visits[1] += 1;
        if reads.visits[1] > limit[0] {
            return Err("computed");
        }
        let mut r = Reader::new(&bytes[pc..]);
        let op = r.u8().ok().and_then(O::from_wire).ok_or("computed")?;
        let mut n = 0;
        for operand in op.operands() {
            n = match operand {
                Operand::U8 | Operand::Enum(_) => r.u8().map(u64::from),
                Operand::U16 => r.u16().map(u64::from),
                Operand::F64 => r.u64(),
                _ => r.u32().map(u64::from),
            }
            .or(Err("computed"))?;
        }
        pc += r.position();
        let literal = |v| Abs::Term(Launch::Literal(v));
        let pushed = match (op, op.operands()) {
            (O::Number, _) => literal(Value::Number(f64::from_bits(n))),
            (O::Bool, _) => literal(Value::Bool(n != 0)),
            (O::Str, _) if lookup.token(reads, StrId(n as u32)) => {
                return Err("reads a Forma token")
            }
            (O::Str, _) => literal(Value::str(plan.str(StrId(n as u32)))),
            (O::LoadSlot, _) if plan.router.is_some_and(|s| u64::from(s.0) == n) => Abs::Router,
            (O::LoadSlot, _) => return Err("reads state"),
            (_, [Operand::Idx("resources" | "mutations")]) => return Err("reads a reply"),
            (O::LoadDerive, _) if plan.derives[n as usize].owner.is_none() => body(
                plan.derives[n as usize].body,
                0,
                vec![],
                vec![],
                (reads, lookup, limit),
            )?,
            (O::LoadParam | O::LoadItem | O::LoadBound | O::LoadIndex | O::LoadDerive, _) => {
                return Err("reads below the root")
            }
            (O::Call, _) => match (Stdlib::from_wire(n as u8), stack.pop()) {
                (Some(Stdlib::Top), Some(Abs::Router)) => Abs::Entry,
                (Some(Stdlib::SearchParam), Some(Abs::Term(Launch::Literal(q)))) => {
                    match (stack.pop(), q.as_str()) {
                        (Some(Abs::Entry), Some(q)) => Abs::Term(Launch::Query(q.into())),
                        _ => return Err("a query parameter not named by a literal"),
                    }
                }
                (Some(Stdlib::SearchParam), _) => {
                    return Err("a query parameter not named by a literal")
                }
                (Some(Stdlib::PerformanceNow | Stdlib::FormatTime | Stdlib::FormatDate), _) => {
                    return Err("reads the clock")
                }
                _ => return Err("computed"),
            },
            (O::Field, _) => match (stack.pop(), n) {
                (Some(Abs::Entry), 1) => Abs::Term(Launch::RouteName),
                (Some(Abs::Entry), 4) => Abs::Params,
                (Some(Abs::Params), k) => Abs::Term(Launch::Param(k as u16)),
                _ => return Err("reads the launch URL beyond its route name and parameters"),
            },
            (O::Eq | O::Ne | O::Not, _) => {
                let b = term(&mut stack)?;
                let t = match (op, b) {
                    (O::Not, b) => b,
                    (_, b) => match (term(&mut stack)?, b) {
                        // The machine traps comparing two kinds, refusing `Open`.
                        (a, b) if kind(&a).is_none() || kind(&a) != kind(&b) => {
                            return Err("compares values of different kinds")
                        }
                        (Launch::Literal(a), Launch::Literal(b)) => {
                            Launch::Literal(Value::Bool(a == b))
                        }
                        (a, b) => Launch::Eq(Box::new(a), Box::new(b)),
                    },
                };
                Abs::Term(match (op, t) {
                    (O::Eq, t) => t,
                    (_, Launch::Literal(Value::Bool(b))) => Launch::Literal(Value::Bool(!b)),
                    (_, t) => Launch::Not(Box::new(t)),
                })
            }
            (O::BindLocal, _) => {
                locals.push(stack.pop().ok_or("computed")?);
                continue;
            }
            (O::LoadLocal, _) => locals.get(n as usize).cloned().ok_or("computed")?,
            (O::DropLocal, _) => {
                locals.pop();
                continue;
            }
            (O::Jump, _) => {
                pc = n as usize;
                continue;
            }
            (O::JumpIfFalse, _) => match term(&mut stack)? {
                Launch::Literal(Value::Bool(b)) => {
                    pc = if b { pc } else { n as usize };
                    continue;
                }
                c => {
                    let copied = stack.iter().chain(&locals).map(nodes).sum();
                    built(&mut reads.visits, limit, copied)?;
                    let yes = body(
                        code,
                        pc,
                        stack.clone(),
                        locals.clone(),
                        (reads, lookup, limit),
                    )?;
                    let no = body(code, n as usize, stack, locals, (reads, lookup, limit))?;
                    return match (yes, no) {
                        (Abs::Term(a), Abs::Term(b)) => {
                            built(&mut reads.visits, limit, 1)?;
                            Ok(Abs::Term(Launch::If(Box::new(c), Box::new(a), Box::new(b))))
                        }
                        _ => Err("computed"),
                    };
                }
            },
            (O::Return, _) => return stack.pop().ok_or("computed"),
            _ => return Err("computed"),
        };
        // The term nodes this step made: a copy of a local's, a `!=`'s `Eq` and `Not`, and one
        // for any other term; a derive's were counted as its body made them.
        let made = match (op, &pushed) {
            (O::LoadLocal, a) => nodes(a),
            (O::LoadDerive, _) | (_, Abs::Router | Abs::Entry | Abs::Params) => 0,
            (O::Ne, _) => 2,
            _ => 1,
        };
        built(&mut reads.visits, limit, made)?;
        stack.push(pushed);
    }
}

/// Counts `n` term nodes built, refusing a row past its bound.
#[inline]
fn built(visits: &mut [u32; 7], limit: [u32; 2], n: u32) -> Result<(), &'static str> {
    visits[2] += n;
    match visits[2] > limit[1] {
        true => Err("too large a term"),
        false => Ok(()),
    }
}

/// The nodes of `a`'s term.
fn nodes<V>(a: &Abs<V>) -> u32 {
    fn count<V>(t: &Launch<V>) -> u32 {
        1 + match t {
            Launch::Eq(a, b) => count(a) + count(b),
            Launch::Not(a) => count(a),
            Launch::If(c, a, b) => count(c) + count(a) + count(b),
            _ => 0,
        }
    }
    match a {
        Abs::Term(t) => count(t),
        _ => 0,
    }
}

/// The kind of value `t` is, when every way it reads gives one: number, boolean or string.
#[inline]
fn kind(t: &Launch) -> Option<u8> {
    match t {
        Launch::Literal(Value::Number(_)) => Some(0),
        Launch::Literal(Value::Bool(_)) | Launch::Eq(..) | Launch::Not(_) => Some(1),
        Launch::Literal(v) => v.as_str().map(|_| 2),
        Launch::RouteName | Launch::Param(_) | Launch::Query(_) => Some(2),
        Launch::If(_, a, b) => kind(a).filter(|k| kind(b) == Some(*k)),
    }
}

/// The top of `stack` as what the launch URL decides.
fn term<V>(stack: &mut Vec<Abs<V>>) -> Result<Launch<V>, &'static str> {
    match stack.pop() {
        Some(Abs::Term(t)) => Ok(t),
        _ => Err("computed"),
    }
}
