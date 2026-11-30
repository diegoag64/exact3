//! The check that the two ports are the same work, without which a timing means
//! nothing: after a fixed 600-tick script, exact3's cube rotations and forest
//! positions agree with exact2's within tolerances fixed before the run. The two
//! engines' math libraries differ, so agreement is not to the bit.
//!
//! The script: cubes turn for 600 ticks. In the forest the player walks east for
//! 300 day ticks, the cycle moves past the day, and 300 night ticks follow
//! (`scale.rs`'s drive). Both sides print the same lines: `quat <label> x y z w`,
//! `pos <label> x y z` and one `scalar` line of name and value pairs.

use crate::cubes::{Cubes, CubesArgs, Orbit, Spin};
use crate::drive::SEED;
use crate::forest::camp::{Cycle, Fire, DAY};
use crate::forest::creatures::{Deer, Wolf};
use crate::forest::grove::Grove;
use crate::forest::player::{Child, Item, Player};
use crate::forest::{Forest, Named, Options};
use exact_game_core::math::{Quat, Vec3};
use exact_game_core::{Identity, InputEvent, InputKind, Player as Seat, Sim, Tick, Transform};
use std::collections::BTreeMap;
use std::fmt::Write;

/// The largest difference allowed in a component of a unit quaternion, taken
/// against whichever sign of the other is nearer.
pub const ROTATION: f64 = 1e-4;
/// The largest difference allowed in a coordinate, in metres.
pub const POSITION: f64 = 1e-3;
/// The largest difference allowed in a scalar, relative to the larger of one and
/// its size.
pub const SCALAR: f64 = 1e-4;

fn quat(out: &mut String, label: &str, q: Quat) {
    writeln!(out, "quat {label} {} {} {} {}", q.x, q.y, q.z, q.w).unwrap();
}

fn pos(out: &mut String, label: &str, v: Vec3) {
    writeln!(out, "pos {label} {} {} {}", v.x, v.y, v.z).unwrap();
}

/// exact3's lines after the cubes' script.
pub fn cubes(args: CubesArgs) -> String {
    let mut sim = Sim::new::<Cubes>(args, SEED, Identity::default()).expect("cubes registers");
    sim.step(600);
    let (w, mut out) = (sim.world(), String::new());
    let mut i = 0;
    w.query::<(&Spin, &Transform)>().for_each(|(_, t)| {
        quat(&mut out, &format!("cube{i}"), t.0.rotation);
        i += 1;
    });
    w.query::<(&Orbit, &Transform)>().for_each(|(_, t)| {
        pos(&mut out, "camera", t.0.translation);
        quat(&mut out, "camera", t.0.rotation);
    });
    out
}

/// exact3's lines after the forest's script.
pub fn forest(options: Options) -> String {
    let mut sim = Sim::new::<Forest>(options, SEED, Identity::default()).expect("forest registers");
    let east = InputKind::Axis("move".into(), [1.0, 0.0]);
    let at = Tick(sim.tick().0);
    sim.input(InputEvent {
        at,
        player: Seat(0),
        kind: east,
    })
    .expect("the event is for the next tick");
    sim.step(300);
    sim.edit(|w| w.resource_mut::<Cycle>().t = DAY + 1.0);
    sim.step(300);
    let (w, mut out) = (sim.world(), String::new());
    let n = *w.resource::<Named>();
    let places = [
        ("player", n.player),
        ("camera", n.camera),
        ("flashlight", n.flashlight),
        ("sun", n.sun),
        ("deer", n.deer),
        ("flame", n.flame),
    ];
    for (label, e) in places {
        pos(&mut out, label, w.require::<Transform>(e).0.translation);
    }
    let mut i = 0;
    w.query::<(&Transform, &Wolf)>().for_each(|(t, _)| {
        pos(&mut out, &format!("wolf{i}"), t.0.translation);
        i += 1;
    });
    let mut i = 0;
    w.query::<(&Transform, &Child)>().for_each(|(t, _)| {
        pos(&mut out, &format!("child{i}"), t.0.translation);
        i += 1;
    });
    let (p, deer) = (*w.require::<Player>(n.player), *w.require::<Deer>(n.deer));
    let (c, f) = (*w.resource::<Cycle>(), *w.resource::<Fire>());
    writeln!(
        out,
        "scalar health {} hunger {} battery {} cycle {} fuel {} deer_heading {} items {} trees {}",
        p.health,
        p.hunger,
        p.battery,
        c.t,
        f.fuel,
        deer.heading,
        w.query::<&Item>().iter().count(),
        w.resource::<Grove>().standing,
    )
    .unwrap();
    out
}

/// What a comparison found: how many values it compared, and the largest
/// difference of each kind.
#[derive(Debug, Default)]
pub struct Agreement {
    pub compared: usize,
    pub rotation: f64,
    pub position: f64,
    pub scalar: f64,
}

type Values = BTreeMap<String, Vec<f64>>;

fn max_nan(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

fn min_nan(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

fn values(text: &str) -> Result<Values, String> {
    let mut out = Values::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |s: &str| {
            let v = s.parse::<f64>().map_err(|e| format!("`{line}`: {e}"))?;
            if !v.is_finite() {
                return Err(format!("`{line}`: non-finite number `{s}`"));
            }
            Ok(v)
        };
        match words.as_slice() {
            ["quat" | "pos", label, rest @ ..] => {
                let key = format!("{} {label}", words[0]);
                out.insert(
                    key,
                    rest.iter().map(|s| number(s)).collect::<Result<_, _>>()?,
                );
            }
            ["scalar", pairs @ ..] => {
                for pair in pairs.chunks(2) {
                    out.insert(format!("scalar {}", pair[0]), vec![number(pair[1])?]);
                }
            }
            [] => {}
            _ => return Err(format!("an unknown line: `{line}`")),
        }
    }
    Ok(out)
}

/// Compares exact2's lines with exact3's: every value of one is in the other, and
/// within its tolerance.
pub fn compare(exact2: &str, exact3: &str) -> Result<Agreement, String> {
    let (a, b) = (values(exact2)?, values(exact3)?);
    let (only2, only3): (Vec<_>, Vec<_>) = (
        a.keys().filter(|k| !b.contains_key(*k)).collect(),
        b.keys().filter(|k| !a.contains_key(*k)).collect(),
    );
    if !only2.is_empty() || !only3.is_empty() {
        return Err(format!(
            "the two engines report different things: exact2 alone {only2:?}, exact3 alone {only3:?}"
        ));
    }
    if a.is_empty() {
        return Err("nothing to compare".into());
    }
    let mut found = Agreement::default();
    for (key, x) in &a {
        let y = &b[key];
        if x.len() != y.len() {
            return Err(format!("`{key}` has {} values and {}", x.len(), y.len()));
        }
        let (difference, bound) = if key.starts_with("quat") {
            let apart = |sign: f64| -> f64 {
                x.iter()
                    .zip(y)
                    .map(|(p, q)| (p - sign * q).abs())
                    .fold(0.0, max_nan)
            };
            let d = min_nan(apart(1.0), apart(-1.0));
            found.rotation = max_nan(found.rotation, d);
            (d, ROTATION)
        } else if key.starts_with("pos") {
            let d = x
                .iter()
                .zip(y)
                .map(|(p, q)| (p - q).abs())
                .fold(0.0, max_nan);
            found.position = max_nan(found.position, d);
            (d, POSITION)
        } else {
            let d = (x[0] - y[0]).abs() / x[0].abs().max(1.0);
            found.scalar = max_nan(found.scalar, d);
            (d, SCALAR)
        };
        if difference > bound || difference.is_nan() {
            return Err(format!(
                "`{key}` differs by {difference:e} (tolerance {bound:e}): exact2 {x:?}, exact3 {y:?}"
            ));
        }
        found.compared += x.len();
    }
    Ok(found)
}
