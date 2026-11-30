//! Independent binary64-safe linear and structural certificate validator (`LLP 1196` D3b).
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const SAFE_INT_MAX: i128 = (1i128 << 53) - 1;
pub const SAFE_INT_MIN: i128 = -SAFE_INT_MAX;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VarDomain {
    pub name: String,
    pub proven_finite: bool,
    pub proven_integral: bool,
    pub bounds: Option<(i128, i128)>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearIneq {
    pub terms: Vec<(String, i128)>,
    pub rhs: i128,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArithOp {
    Add,
    Sub,
    MulConst(i128),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeArithCheck {
    pub op: ArithOp,
    pub lhs_var: String,
    pub rhs_var: Option<String>,
    pub lhs: (i128, i128),
    pub rhs: (i128, i128),
    pub out: (i128, i128),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitRule {
    Bool(String),
    EnumTag(String, Vec<String>),
    IntOrder(String, String),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CertNode {
    Farkas(Vec<(usize, u128)>),
    Equality(String, String),
    BoolContradiction(String),
    SafeArith(Vec<SafeArithCheck>, Box<CertNode>),
    CaseSplit(SplitRule, Vec<(String, CertNode)>),
    FrameOnlyWrites {
        allowed: Vec<String>,
        writes: Vec<String>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Certificate {
    pub obligation: String,
    pub ir_digest: String,
    pub claim_digest: String,
    pub step_limit: usize,
    pub checker_version: u32,
    pub domains: Vec<VarDomain>,
    pub base_ineqs: Vec<LinearIneq>,
    pub base_bools: Vec<(String, bool)>,
    pub base_eqs: Vec<(String, String)>,
    pub base_neqs: Vec<(String, String)>,
    pub root: CertNode,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validated {
    pub obligation: String,
    pub steps_checked: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError(pub String);
impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

struct Ctx<'a> {
    domains: BTreeMap<&'a str, &'a VarDomain>,
    ineqs: Vec<LinearIneq>,
    bools: BTreeMap<String, u8>,
    eqs: Vec<(String, String)>,
    neqs: Vec<(String, String)>,
    steps: usize,
    limit: usize,
}
fn err(m: impl Into<String>) -> ValidationError {
    ValidationError(m.into())
}
fn ok_range((lo, hi): (i128, i128)) -> bool {
    lo <= hi && lo >= SAFE_INT_MIN && hi <= SAFE_INT_MAX
}

pub fn validate(cert: &Certificate) -> Result<Validated, ValidationError> {
    if cert.step_limit == 0 || cert.ir_digest.is_empty() || cert.claim_digest.is_empty() {
        return Err(err("invalid certificate header"));
    }
    let mut domains = BTreeMap::new();
    for d in &cert.domains {
        if d.bounds.is_some_and(|b| !ok_range(b)) {
            return Err(err(format!(
                "domain `{}` outside binary64 safe range",
                d.name
            )));
        }
        domains.insert(d.name.as_str(), d);
    }
    let mut ctx = Ctx {
        domains,
        ineqs: cert.base_ineqs.clone(),
        bools: BTreeMap::new(),
        eqs: cert.base_eqs.clone(),
        neqs: cert.base_neqs.clone(),
        steps: 0,
        limit: cert.step_limit,
    };
    for (v, b) in &cert.base_bools {
        *ctx.bools.entry(v.clone()).or_insert(0) |= if *b { 1 } else { 2 };
    }
    check_node(&mut ctx, &cert.root)?;
    Ok(Validated {
        obligation: cert.obligation.clone(),
        steps_checked: ctx.steps,
    })
}

fn require_fi(ctx: &Ctx<'_>, var: &str) -> Result<(), ValidationError> {
    let d = ctx
        .domains
        .get(var)
        .ok_or_else(|| err(format!("undeclared `{var}`")))?;
    (d.proven_finite && d.proven_integral)
        .then_some(())
        .ok_or_else(|| err(format!("`{var}` lacks proven finiteness/integrality")))
}

fn check_arith(ctx: &Ctx<'_>, c: &SafeArithCheck) -> Result<(), ValidationError> {
    require_fi(ctx, &c.lhs_var)?;
    if let Some(rv) = &c.rhs_var {
        require_fi(ctx, rv)?;
    }
    if !ok_range(c.lhs) || !ok_range(c.rhs) || !ok_range(c.out) {
        return Err(err("safe-arith bounds outside binary64 safe range"));
    }
    let res = match c.op {
        ArithOp::Add => c
            .lhs
            .0
            .checked_add(c.rhs.0)
            .zip(c.lhs.1.checked_add(c.rhs.1)),
        ArithOp::Sub => c
            .lhs
            .0
            .checked_sub(c.rhs.1)
            .zip(c.lhs.1.checked_sub(c.rhs.0)),
        ArithOp::MulConst(k) => c
            .lhs
            .0
            .checked_mul(k)
            .zip(c.lhs.1.checked_mul(k))
            .map(|(a, b)| (a.min(b), a.max(b))),
    };
    let (lo, hi) = res.ok_or_else(|| err("arithmetic overflow in safe check"))?;
    if !ok_range((lo, hi)) || lo < c.out.0 || hi > c.out.1 {
        return Err(err(format!(
            "range [{lo}, {hi}] exceeds [{}, {}]",
            c.out.0, c.out.1
        )));
    }
    Ok(())
}

fn check_node(ctx: &mut Ctx<'_>, node: &CertNode) -> Result<(), ValidationError> {
    ctx.steps += 1;
    if ctx.steps > ctx.limit {
        return Err(err("certificate exceeded step limit"));
    }
    match node {
        CertNode::Farkas(weights) => check_farkas(ctx, weights),
        CertNode::Equality(a, b) => {
            let has = ctx
                .neqs
                .iter()
                .any(|(x, y)| (x == a && y == b) || (x == b && y == a));
            if !has
                || [a.as_str(), b.as_str()]
                    .iter()
                    .any(|v| ctx.domains.get(v).is_some_and(|d| !d.proven_finite))
            {
                return Err(err("invalid or non-finite equality step"));
            }
            reachable_eq(&ctx.eqs, a, b)
                .then_some(())
                .ok_or_else(|| err("equality disconnected"))
        }
        CertNode::BoolContradiction(v) => (ctx.bools.get(v) == Some(&3))
            .then_some(())
            .ok_or_else(|| err("bool contradiction missing")),
        CertNode::SafeArith(checks, inner) => {
            for c in checks {
                check_arith(ctx, c)?;
            }
            check_node(ctx, inner)
        }
        CertNode::CaseSplit(rule, branches) => check_split(ctx, rule, branches),
        CertNode::FrameOnlyWrites { allowed, writes } => {
            let allow: BTreeSet<&str> = allowed.iter().map(String::as_str).collect();
            writes
                .iter()
                .all(|w| allow.contains(w.as_str()))
                .then_some(())
                .ok_or_else(|| err("frame write outside allowlist"))
        }
    }
}

fn check_farkas(ctx: &Ctx<'_>, weights: &[(usize, u128)]) -> Result<(), ValidationError> {
    if weights.is_empty() || weights.iter().all(|(_, w)| *w == 0) {
        return Err(err("empty Farkas weights"));
    }
    let (mut coeffs, mut rhs_sum): (BTreeMap<String, i128>, i128) = (BTreeMap::new(), 0);
    for &(idx, wu) in weights {
        let w = i128::try_from(wu).map_err(|_| err("weight overflow"))?;
        let iq = ctx.ineqs.get(idx).ok_or_else(|| err("bad premise index"))?;
        for (var, c) in &iq.terms {
            require_fi(ctx, var)?;
            let p = c.checked_mul(w).ok_or_else(|| err("coeff overflow"))?;
            let e = coeffs.entry(var.clone()).or_insert(0);
            *e = e.checked_add(p).ok_or_else(|| err("sum overflow"))?;
        }
        let rp = iq.rhs.checked_mul(w).ok_or_else(|| err("rhs overflow"))?;
        rhs_sum = rhs_sum
            .checked_add(rp)
            .ok_or_else(|| err("rhs sum overflow"))?;
    }
    (coeffs.values().all(|&v| v == 0) && rhs_sum < 0)
        .then_some(())
        .ok_or_else(|| err(format!("Farkas failed (rhs={rhs_sum})")))
}

fn check_split(
    ctx: &mut Ctx<'_>,
    rule: &SplitRule,
    branches: &[(String, CertNode)],
) -> Result<(), ValidationError> {
    let labels: BTreeSet<&str> = branches.iter().map(|(l, _)| l.as_str()).collect();
    let ok = match rule {
        SplitRule::Bool(_) => {
            branches.len() == 2 && labels.contains("true") && labels.contains("false")
        }
        SplitRule::EnumTag(_, vs) => {
            !vs.is_empty() && vs.iter().all(|v| labels.contains(v.as_str()))
        }
        SplitRule::IntOrder(l, r) => {
            require_fi(ctx, l)?;
            require_fi(ctx, r)?;
            branches.len() == 2 && labels.contains("lt") && labels.contains("ge")
        }
    };
    if !ok {
        return Err(err("non-exhaustive case split"));
    }
    for (label, proof) in branches {
        let (ni, ne, sb) = (ctx.ineqs.len(), ctx.eqs.len(), ctx.bools.clone());
        match rule {
            SplitRule::Bool(v) => {
                *ctx.bools.entry(v.clone()).or_insert(0) |= if label == "true" { 1 } else { 2 }
            }
            SplitRule::EnumTag(v, _) => ctx.eqs.push((v.clone(), format!("tag::{label}"))),
            SplitRule::IntOrder(l, r) => {
                let (a, b, rhs) = if label == "lt" { (l, r, -1) } else { (r, l, 0) };
                ctx.ineqs.push(LinearIneq {
                    terms: vec![(a.clone(), 1), (b.clone(), -1)],
                    rhs,
                });
            }
        }
        let res = check_node(ctx, proof);
        ctx.ineqs.truncate(ni);
        ctx.eqs.truncate(ne);
        ctx.bools = sb;
        res?;
    }
    Ok(())
}

fn reachable_eq(eqs: &[(String, String)], start: &str, goal: &str) -> bool {
    let (mut seen, mut stack) = (BTreeSet::from([start.to_string()]), vec![start.to_string()]);
    while let Some(cur) = stack.pop() {
        if cur == goal {
            return true;
        }
        for (a, b) in eqs {
            if let Some(n) = (a == &cur)
                .then_some(b)
                .or_else(|| (b == &cur).then_some(a))
            {
                if seen.insert(n.clone()) {
                    stack.push(n.clone());
                }
            }
        }
    }
    false
}
