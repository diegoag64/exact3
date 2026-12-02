//! The launch set (LLP 1162.000 D3): one row for each root declared-source `GET` whose gate
//! and arguments the launch URL decides, derived from the plan alone, so a host can send it
//! before `Open` asks. Any other resource derives no row and names why; none derives a wrong
//! one. Every item is generic or `#[inline]`, so a product that never derives a set compiles
//! none of it.

use crate::{bytes::Reader, Opcode as O, Operand, Plan, Stdlib, StrId, Value};

/// What a launch URL decides: a literal, the top route entry's name or one of its path
/// parameters, or a test over those.
#[derive(Clone, Debug, PartialEq)]
pub enum Launch<V = Value> {
    /// A literal.
    Literal(V),
    /// The top route entry's name.
    RouteName,
    /// The top entry's path parameter at this place of the route table's parameter record
    /// (`exact_route::Table::param_names`); unbound, it is empty.
    Param(u16),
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
    /// Each source parameter's name and its argument: a literal, the route name or a path
    /// parameter.
    pub args: Vec<(S, Launch)>,
}

/// A plan's launch set: at most [`LAUNCH_ROWS`] rows, and each resource that derives none
/// with why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaunchSet<S = String> {
    /// The rows.
    pub rows: Vec<LaunchRow<S>>,
    /// Each resource that derives no row, and why.
    pub refused: Vec<(S, &'static str)>,
    /// The cost law's count: resources visited, instructions read, term nodes built and
    /// declared sources read.
    pub visits: [u32; 4],
}

/// The most rows a set holds: a plan that would derive more derives none.
pub const LAUNCH_ROWS: usize = 8;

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
        let mut set = Self {
            rows: Vec::new(),
            refused: Vec::new(),
            visits: [0; 4],
        };
        let (mut asks, mut placeholder) = (
            std::collections::BTreeMap::new(),
            vec![false; plan.resources.len()],
        );
        // Each declared source by name, read once; the first of a name is the one `Open` asks.
        let mut fetches = std::collections::BTreeMap::new();
        for f in &plan.fetches {
            set.visits[3] += 1;
            let name = plan.str(plan.sources[f.source.0 as usize].name);
            fetches.entry(name).or_insert(f);
        }
        for r in &plan.resources {
            *asks.entry(r.source).or_insert(0) += 1;
            if let Some(p) = r.placeholder {
                placeholder[p.0 as usize] = true;
            }
        }
        for (r, placeholder) in plan.resources.iter().zip(placeholder) {
            set.visits[0] += 1;
            set.visits[3] += 1;
            let (name, fetch) = (plan.str(r.name), fetches.get(plan.str(r.source)).copied());
            let parts = fetch.map_or(Vec::new(), |f| plan.fetch_parts(f.headers).collect());
            let why = match fetch {
                _ if !r.each.is_empty() || placeholder => "not a root resource",
                _ if r.initial.len > 0 => "answered at build",
                None => "not a declared source",
                Some(f) if plan.str(f.method) != "GET" => "not a GET",
                Some(f) if !plan.str(f.body).is_empty() => "sends a body",
                _ if parts.iter().any(|(_, v)| v.contains("{secret:")) => "names a secret",
                _ if parts.iter().any(|(_, v)| v.contains('{')) => "a templated header",
                _ if asks[&r.source] > 1 => "another resource asks its source",
                Some(f) => match read::<S>(plan, r, &mut set.visits) {
                    Err(why) => why,
                    Ok((gate, args)) => {
                        let text = |id| S::from(plan.str(id));
                        let names = plan.fetch_parts(f.params).map(|(n, _)| S::from(n));
                        let accept = parts.iter().any(|(n, _)| n.eq_ignore_ascii_case("accept"));
                        let default = (!accept).then_some(("Accept", "application/json"));
                        set.rows.push(LaunchRow {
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
            };
            set.refused.push((name.into(), why));
        }
        if set.rows.len() > LAUNCH_ROWS {
            let over = std::mem::take(&mut set.rows).into_iter();
            set.refused
                .extend(over.map(|row| (row.resource, "over the launch set's cap")));
        }
        set
    }
}

/// A root resource's gate and arguments as what the launch URL decides.
fn read<S>(
    plan: &Plan,
    r: &crate::ResourcesRow,
    visits: &mut [u32; 4],
) -> Result<(Launch, Vec<Launch>), &'static str> {
    // Each resource's reading is bounded, so a fork per branch stays linear in its code, and
    // a local read twice per application cannot double its term past 256 nodes.
    let limit = [visits[1] + 1024, visits[2] + 256];
    let mut read = |code| match body::<S>(plan, code, 0, vec![], vec![], (visits, limit))? {
        Abs::Term(t) => Ok(t),
        _ => Err("computed"),
    };
    let gate = match r.gate.iter().next() {
        Some(g) => read(plan.arg(g).expr)?,
        None => Launch::Literal(Value::Bool(true)),
    };
    let args = (r.args.iter())
        .map(|a| read(plan.arg(a).expr))
        .collect::<Result<Vec<_>, _>>()?;
    match (
        &gate,
        args.iter()
            .all(|a| matches!(a, Launch::Literal(_) | Launch::RouteName | Launch::Param(_))),
    ) {
        (Launch::Literal(Value::Bool(false)), _) => Err("never asked at launch"),
        (_, false) => Err("an argument the launch URL does not name"),
        _ => Ok((gate, args)),
    }
}

/// The value of `code` from `pc`, given its stack and locals; a branch on what the launch URL
/// decides reads both ways. Anything else refuses, named.
fn body<S>(
    plan: &Plan,
    code: crate::Code,
    mut pc: usize,
    mut stack: Vec<Abs>,
    mut locals: Vec<Abs>,
    (visits, limit): (&mut [u32; 4], [u32; 2]),
) -> Result<Abs, &'static str> {
    let bytes = plan.code(code);
    loop {
        visits[1] += 1;
        if visits[1] > limit[0] {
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
            (O::Str, _) if plan.theme.iter().any(|t| t.name == StrId(n as u32)) => {
                return Err("reads a Forma token")
            }
            (O::Str, _) => literal(Value::str(plan.str(StrId(n as u32)))),
            (O::LoadSlot, _) if plan.router.is_some_and(|s| u64::from(s.0) == n) => Abs::Router,
            (O::LoadSlot, _) => return Err("reads state"),
            (_, [Operand::Idx("resources" | "mutations")]) => return Err("reads a reply"),
            (O::LoadDerive, _) if plan.derives[n as usize].owner.is_none() => body::<S>(
                plan,
                plan.derives[n as usize].body,
                0,
                vec![],
                vec![],
                (visits, limit),
            )?,
            (O::LoadParam | O::LoadItem | O::LoadBound | O::LoadIndex | O::LoadDerive, _) => {
                return Err("reads below the root")
            }
            (O::Call, _) => match (Stdlib::from_wire(n as u8), stack.pop()) {
                (Some(Stdlib::Top), Some(Abs::Router)) => Abs::Entry,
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
                    built(visits, limit, copied)?;
                    let yes = body::<S>(
                        plan,
                        code,
                        pc,
                        stack.clone(),
                        locals.clone(),
                        (visits, limit),
                    )?;
                    let no = body::<S>(plan, code, n as usize, stack, locals, (visits, limit))?;
                    return match (yes, no) {
                        (Abs::Term(a), Abs::Term(b)) => {
                            Ok(Abs::Term(Launch::If(Box::new(c), Box::new(a), Box::new(b))))
                        }
                        _ => Err("computed"),
                    };
                }
            },
            (O::Return, _) => return stack.pop().ok_or("computed"),
            _ => return Err("computed"),
        };
        built(
            visits,
            limit,
            if op == O::LoadLocal {
                nodes(&pushed)
            } else {
                1
            },
        )?;
        stack.push(pushed);
    }
}

/// Counts `n` term nodes built, refusing a row past its bound.
#[inline]
fn built(visits: &mut [u32; 4], limit: [u32; 2], n: u32) -> Result<(), &'static str> {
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
        _ => 1,
    }
}

/// The kind of value `t` is, when every way it reads gives one: number, boolean or string.
#[inline]
fn kind(t: &Launch) -> Option<u8> {
    match t {
        Launch::Literal(Value::Number(_)) => Some(0),
        Launch::Literal(Value::Bool(_)) | Launch::Eq(..) | Launch::Not(_) => Some(1),
        Launch::Literal(v) => v.as_str().map(|_| 2),
        Launch::RouteName | Launch::Param(_) => Some(2),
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
