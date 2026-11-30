//! Deterministic Fourier-Motzkin linear solver emitting exact Farkas witnesses (`LLP 1196` D3b).
#![forbid(unsafe_code)]

use contract_certify_validator::LinearIneq;
use std::collections::BTreeMap;

#[derive(Clone)]
struct Row(BTreeMap<String, i128>, i128, BTreeMap<usize, u128>);

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

fn combine_rows(rp: &Row, mp: i128, rn: &Row, mn: i128) -> Option<Row> {
    let rhs = rp.1.checked_mul(mp)?.checked_add(rn.1.checked_mul(mn)?)?;
    let (mut t, mut w) = (
        BTreeMap::<String, i128>::new(),
        BTreeMap::<usize, u128>::new(),
    );
    for (m, k) in [(&rp.0, mp), (&rn.0, mn)] {
        for (v, c) in m {
            let e = t.entry(v.clone()).or_insert(0);
            *e = e.checked_add(c.checked_mul(k)?)?;
        }
    }
    t.retain(|_, v| *v != 0);
    for (m, k) in [(&rp.2, mp as u128), (&rn.2, mn as u128)] {
        for (i, c) in m {
            let e = w.entry(*i).or_insert(0);
            *e = e.checked_add(c.checked_mul(k)?)?;
        }
    }
    let g = t
        .values()
        .map(|v| v.unsigned_abs())
        .chain(w.values().copied())
        .fold(rhs.unsigned_abs(), gcd);
    let mut row = Row(t, rhs, w);
    if g > 1 {
        row.1 /= g as i128;
        row.0.values_mut().for_each(|v| *v /= g as i128);
        row.2.values_mut().for_each(|v| *v /= g);
    }
    Some(row)
}

pub fn solve_farkas(ineqs: &[LinearIneq], left: &mut usize) -> Option<Vec<(usize, u128)>> {
    let mut rows = Vec::new();
    for (idx, iq) in ineqs.iter().enumerate() {
        *left = left.checked_sub(1)?;
        let mut t = BTreeMap::new();
        for (v, c) in &iq.terms {
            if *c != 0 {
                *t.entry(v.clone()).or_insert(0) += *c;
            }
        }
        t.retain(|_, v| *v != 0);
        if t.is_empty() && iq.rhs < 0 {
            return Some(vec![(idx, 1)]);
        }
        rows.push(Row(t, iq.rhs, BTreeMap::from([(idx, 1)])));
    }
    while let Some(var) = rows.iter().flat_map(|r| r.0.keys()).min().cloned() {
        let (mut pos, mut neg, mut rest) = (vec![], vec![], vec![]);
        for r in rows {
            match r.0.get(&var).copied().unwrap_or(0) {
                c if c > 0 => pos.push((c, r)),
                c if c < 0 => neg.push((-c, r)),
                _ => rest.push(r),
            }
        }
        for (cp, rp) in &pos {
            for (cn, rn) in &neg {
                *left = left.checked_sub(1)?;
                let g = gcd(*cp as u128, *cn as u128) as i128;
                let Some(c) = combine_rows(rp, *cn / g, rn, *cp / g) else {
                    continue;
                };
                if c.0.is_empty() && c.1 < 0 {
                    return Some(c.2.into_iter().filter(|(_, w)| *w > 0).collect());
                }
                if rest.len() < 128 {
                    rest.push(c);
                }
            }
        }
        rows = rest;
    }
    rows.into_iter()
        .find(|r| r.0.is_empty() && r.1 < 0)
        .map(|r| r.2.into_iter().filter(|(_, w)| *w > 0).collect())
}

pub fn infer_bounds(ineqs: &[LinearIneq], var: &str) -> (Option<i128>, Option<i128>) {
    let (mut lo, mut hi): (Option<i128>, Option<i128>) = (None, None);
    for iq in ineqs {
        if let [(v, c)] = iq.terms.as_slice() {
            if v == var && *c > 0 {
                hi = Some(hi.map_or(iq.rhs.div_euclid(*c), |x| x.min(iq.rhs.div_euclid(*c))));
            } else if v == var && *c < 0 {
                let b = (-iq.rhs - *c - 1).div_euclid(-*c);
                lo = Some(lo.map_or(b, |x| x.max(b)));
            }
        }
    }
    (lo, hi)
}
