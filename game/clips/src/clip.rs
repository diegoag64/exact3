//! A clip: channels of keys over ticks, markers at ticks, and a length in ticks.

use crate::library::ClipId;
use crate::{refusal as no, seeded, Seeded};
use exact_game_core::data::refusal::Fragment;
use exact_game_core::data::{shared_sort_by, DecodeError, Reader, Shape, Writer};
use exact_game_core::math::{Lerp, Quat, Vec2, Vec3};
use exact_game_core::Data;
use std::fmt;

/// The longest clip, in ticks: a phase in 16.16 fixed point fits a `u32`.
pub const MAX_LENGTH: u32 = 0xffff;

/// What a channel holds. Every value is kept as four `f32`s; the kinds with fewer
/// leave the rest zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
#[data(name = "clips.Kind")]
pub enum Kind {
    Number,
    Vec2,
    Vec3,
    /// A quaternion, interpolated along the shorter arc.
    Rotation,
    /// Red, green, blue and alpha.
    Colour,
    /// A whole number that steps: a sprite's frame.
    Frame,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Number => "Number",
            Kind::Vec2 => "Vec2",
            Kind::Vec3 => "Vec3",
            Kind::Rotation => "Rotation",
            Kind::Colour => "Colour",
            Kind::Frame => "Frame",
        }
    }

    fn width(self) -> usize {
        match self {
            Kind::Number | Kind::Frame => 1,
            Kind::Vec2 => 2,
            Kind::Vec3 => 3,
            Kind::Rotation | Kind::Colour => 4,
        }
    }
}

/// A value a channel holds, and how it is kept.
pub trait Value: Copy {
    const KIND: Kind;
    fn pack(self) -> [f32; 4];
    fn unpack(v: [f32; 4]) -> Self;
}

macro_rules! values {
    ($($(#[$doc:meta])* $ty:ty: $kind:ident, |$s:ident| $pack:expr, |$v:ident| $unpack:expr;)*) => {$(
        $(#[$doc])*
        impl Value for $ty {
            const KIND: Kind = Kind::$kind;
            fn pack(self) -> [f32; 4] {
                let $s = self;
                $pack
            }
            fn unpack($v: [f32; 4]) -> $ty {
                $unpack
            }
        }
    )*};
}

values! {
    f32: Number, |s| [s, 0.0, 0.0, 0.0], |v| v[0];
    Vec2: Vec2, |s| [s.x, s.y, 0.0, 0.0], |v| Vec2::new(v[0], v[1]);
    Vec3: Vec3, |s| [s.x, s.y, s.z, 0.0], |v| Vec3::new(v[0], v[1], v[2]);
    Quat: Rotation, |s| [s.x, s.y, s.z, s.w], |v| Quat { x: v[0], y: v[1], z: v[2], w: v[3] };
    /// A colour: red, green, blue and alpha.
    [f32; 4]: Colour, |s| s, |v| v;
    /// A frame, at most 2^24 from zero so an `f32` holds it exactly. One further out
    /// is kept as 2^25 with its sign, which no clip accepts, so none rounds into range.
    i32: Frame, |s| [frame(s), 0.0, 0.0, 0.0], |v| v[0] as i32;
}

/// A frame as a channel keeps it: checked on the integer, before it is rounded.
fn frame(f: i32) -> f32 {
    match f.unsigned_abs() <= 1 << 24 {
        true => f as f32,
        false => f.signum() as f32 * (1 << 25) as f32,
    }
}

/// How a key moves to the next: held until it, along a line, or along a cubic
/// with the tangent leaving this key and the one arriving at the next, in units a
/// tick.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "clips.Interp")]
pub enum Interp {
    Step,
    Linear,
    Cubic { out: [f32; 4], into: [f32; 4] },
}

/// A value at a tick, and how it moves to the next key.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "clips.Key")]
pub struct Key {
    pub tick: u32,
    pub value: [f32; 4],
    pub interp: Interp,
}

impl Key {
    pub fn step(tick: u32, value: impl Value) -> Key {
        Key::of(tick, value.pack(), Interp::Step)
    }

    pub fn linear(tick: u32, value: impl Value) -> Key {
        Key::of(tick, value.pack(), Interp::Linear)
    }

    /// A key that moves to the next along a cubic leaving at `out` and arriving at
    /// `into`, both in units a tick.
    pub fn cubic<V: Value>(tick: u32, value: V, out: V, into: V) -> Key {
        let (out, into) = (out.pack(), into.pack());
        Key::of(tick, value.pack(), Interp::Cubic { out, into })
    }

    fn of(tick: u32, value: [f32; 4], interp: Interp) -> Key {
        Key {
            tick,
            value,
            interp,
        }
    }
}

/// A named sequence of keys of one kind, in increasing ticks.
#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "clips.Channel")]
pub struct Channel {
    #[data(owned)]
    pub name: String,
    pub kind: Kind,
    #[data(owned)]
    pub keys: Vec<Key>,
}

/// A named moment of a clip.
#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "clips.Marker")]
pub struct Marker {
    pub tick: u32,
    #[data(owned)]
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "clips.Clip")]
pub(crate) struct Parts {
    #[data(owned)]
    name: String,
    length: u32,
    #[data(owned)]
    channels: Vec<Channel>,
    #[data(owned)]
    markers: Vec<Marker>,
    root: Option<u32>,
}

/// Channels of keys over ticks, markers at ticks, and a length in ticks; checked
/// when it is made ([`Draft::finish`]) and when it is decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    parts: Parts,
    id: ClipId,
}

/// A clip being built.
#[derive(Clone, Debug)]
pub struct Draft(Parts);

/// Why a clip, a blend space or a library was refused: what is wrong and how to
/// fix it.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipError(pub Fragment);

impl fmt::Debug for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        let text = self.to_string();
        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
        let text = self.0.data.code;
        f.debug_tuple("ClipError").field(&text).finish()
    }
}

impl From<Fragment> for ClipError {
    fn from(value: Fragment) -> Self {
        Self(value)
    }
}

impl ClipError {
    #[track_caller]
    pub(crate) fn raise(self) -> ! {
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        panic!("{self}");
        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
        exact_game_core::data::refusal::raise_refusal(self.0.data)
    }
}

impl fmt::Display for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        {
            self.0.fmt(f)
        }
        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
        {
            f.write_str(self.0.data.code)
        }
    }
}

impl std::error::Error for ClipError {}

impl Clip {
    /// A clip `length` ticks long, at most [`MAX_LENGTH`].
    pub fn build(name: &str, length: u32) -> Draft {
        Draft(Parts {
            name: name.to_owned(),
            length,
            channels: Vec::new(),
            markers: Vec::new(),
            root: None,
        })
    }

    /// A flipbook: one stepping channel named `frame`, showing each of `frames` for
    /// `ticks` ticks.
    pub fn flipbook(name: &str, frames: &[i32], ticks: u32) -> Result<Clip, ClipError> {
        let length = (frames.len() as u32).checked_mul(ticks);
        let length = length.ok_or_else(|| ClipError(no::flipbook(name.to_owned())))?;
        let keys = frames.iter().enumerate();
        let keys = keys.map(|(i, frame)| Key::step(i as u32 * ticks, *frame));
        Clip::build(name, length)
            .channel("frame", Kind::Frame, keys.collect())
            .finish()
    }

    fn of(parts: Parts) -> Clip {
        let id = ClipId::of(&parts.name);
        Clip { parts, id }
    }

    pub fn name(&self) -> &str {
        &self.parts.name
    }

    /// Its id: a hash of its name ([`ClipId::of`]).
    pub fn id(&self) -> ClipId {
        self.id
    }

    /// Its length in ticks.
    pub fn length(&self) -> u32 {
        self.parts.length
    }

    /// Its length in 16.16 fixed point.
    pub(crate) fn end(&self) -> u64 {
        (self.parts.length as u64) << 16
    }

    pub fn channels(&self) -> &[Channel] {
        &self.parts.channels
    }

    /// Its markers, in increasing ticks, and those at one tick in the order given.
    pub fn markers(&self) -> &[Marker] {
        &self.parts.markers
    }

    /// The channel that moves its entity when a tick runs the clip.
    pub fn root(&self) -> Option<&Channel> {
        self.parts.root.map(|i| &self.parts.channels[i as usize])
    }

    pub fn channel(&self, name: &str) -> Option<&Channel> {
        self.parts.channels.iter().find(|c| c.name == name)
    }
}

impl Draft {
    /// Adds a channel of keys, in increasing ticks.
    pub fn channel(mut self, name: &str, kind: Kind, keys: Vec<Key>) -> Draft {
        let name = name.to_owned();
        self.0.channels.push(Channel { name, kind, keys });
        self
    }

    /// Adds a marker.
    pub fn marker(mut self, tick: u32, name: &str) -> Draft {
        let name = name.to_owned();
        self.0.markers.push(Marker { tick, name });
        self
    }

    /// Names the `Vec3` channel whose change moves the entity a tick runs the clip on.
    pub fn root(mut self, channel: &str) -> Draft {
        let found = self.0.channels.iter().position(|c| c.name == channel);
        self.0.root = Some(found.map_or(u32::MAX, |i| i as u32));
        self
    }

    /// The clip, refused when a channel, a key or a marker is not one it can hold.
    pub fn finish(mut self) -> Result<Clip, ClipError> {
        shared_sort_by(&mut self.0.markers, |a, b| a.tick.cmp(&b.tick));
        check(&self.0)?;
        Ok(Clip::of(self.0))
    }
}

/// Whether a clip's parts are ones every function here can read.
fn check(p: &Parts) -> Result<(), ClipError> {
    let error = |why| ClipError(no::clip(p.name.clone(), why));
    if p.length == 0 || p.length > MAX_LENGTH {
        return Err(error(no::length(p.length, MAX_LENGTH)));
    }
    for (i, c) in p.channels.iter().enumerate() {
        if p.channels[..i].iter().any(|o| o.name == c.name) {
            return Err(error(no::duplicate_channel(c.name.clone())));
        }
        if c.keys.is_empty() {
            return Err(error(no::empty_channel(c.name.clone())));
        }
        for (k, key) in c.keys.iter().enumerate() {
            let refuse = |why| Err(error(no::key(c.name.clone(), k, why)));
            if key.tick > p.length || (k > 0 && key.tick <= c.keys[k - 1].tick) {
                return refuse(no::key_tick(key.tick));
            }
            let width = c.kind.width();
            let canonical = |v: &[f32; 4]| {
                v.iter().all(|x| x.is_finite()) && v[width..].iter().all(|x| x.to_bits() == 0)
            };
            let tangents = match key.interp {
                Interp::Cubic { out, into } => canonical(&out) && canonical(&into),
                _ => true,
            };
            if !canonical(&key.value) || !tangents {
                return refuse(no::finite(c.kind.name()));
            }
            let v = key.value;
            if c.kind == Kind::Rotation {
                let length = v.iter().map(|x| x * x).sum::<f32>();
                if (length - 1.0).abs() > 1e-4 {
                    return refuse(no::rotation());
                }
            }
            let whole = v[0] == (v[0] as i32) as f32 && v[0].abs() <= (1 << 24) as f32;
            if c.kind == Kind::Frame && (!whole || key.interp != Interp::Step) {
                return refuse(no::frame());
            }
            // A next key that is not later is refused as the next key.
            let next = c.keys.get(k + 1).filter(|next| next.tick > key.tick);
            if let (Interp::Cubic { out, into }, Some(next)) = (key.interp, next) {
                if let Err(why) = check_cubic(c.kind, key, next, (out, into)) {
                    return refuse(no::cubic(no::four(out), no::four(into), why));
                }
            }
        }
    }
    if let Some(m) = p.markers.iter().find(|m| m.tick > p.length) {
        return Err(error(no::marker(m.name.clone(), m.tick)));
    }
    let root = p.root.map(|i| p.channels.get(i as usize).map(|c| c.kind));
    if root.is_some_and(|kind| kind != Some(Kind::Vec3)) {
        return Err(error(no::root()));
    }
    Ok(())
}

impl Data for Clip {
    fn encode(&self, w: &mut Writer) {
        self.parts.encode(w);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let at = r.position();
        let parts = Parts::decode(r)?;
        let sorted = parts.markers.windows(2).all(|m| m[0].tick <= m[1].tick);
        match check(&parts) {
            Ok(()) if sorted => Ok(Clip::of(parts)),
            _ => Err(DecodeError::Invalid {
                at,
                what: "a clip `Clip::build(..).finish()` accepts",
            }),
        }
    }
    fn shape() -> Shape {
        Parts::shape()
    }
}

/// Whether the cubic from `a` to `b` stays representable: for a rotation, whether its
/// length stays at least [`SHORTEST`] on the way, so it can be brought back to length
/// one; for any other kind, whether it stays within `f32`.
fn check_cubic(
    kind: Kind,
    a: &Key,
    b: &Key,
    tangents: ([f32; 4], [f32; 4]),
) -> Result<(), Fragment> {
    let span = f64::from(b.tick - a.tick);
    let c = power(kind, a.value, b.value, tangents, span);
    if kind != Kind::Rotation {
        // On 0..1 the cubic is at most the larger end plus 4/27 of a span of each tangent.
        let f = |v: [f32; 4], i: usize| f64::from(v[i]).abs();
        let bound = (0..4).map(|i| {
            let ends = f(a.value, i).max(f(b.value, i));
            ends + 4.0 / 27.0 * span * (f(tangents.0, i) + f(tangents.1, i))
        });
        let bound = bound.fold(0.0, f64::max);
        return match bound <= f64::from(f32::MAX) {
            true => Ok(()),
            false => Err(no::cubic_bound(no::Scientific(bound))),
        };
    }
    // Bisection with the bound |p'| <= |c1| + 2|c2| + 3|c3|: an interval whose middle
    // is longer than SHORTEST by that bound times half its width is clear.
    let length = |v: [f64; 4]| (v.iter().map(|x| x * x).sum::<f64>()).sqrt();
    let slope = length(c[1]) + 2.0 * length(c[2]) + 3.0 * length(c[3]);
    let (mut stack, mut looked) = (vec![(0.0f64, 1.0f64)], 0);
    while let Some((lo, hi)) = stack.pop() {
        let mid = (lo + hi) / 2.0;
        let here = length(eval(&c, mid));
        looked += 1;
        if here < SHORTEST || looked > 1 << 16 {
            return Err(no::cubic_rotation(
                no::Fixed3(here),
                no::Fixed3(mid),
                SHORTEST,
            ));
        }
        if here - slope * (hi - lo) / 2.0 < SHORTEST {
            stack.extend([(lo, mid), (mid, hi)]);
        }
    }
    Ok(())
}

/// The shortest a rotation cubic may become between its keys, whose length is one.
const SHORTEST: f64 = 0.25;

/// A cubic in powers of `s`: `c[0] + c[1]·s + c[2]·s² + c[3]·s³`, from `a` to `b` over
/// `span` ticks with tangents a tick; a rotation's far end and tangent on the near side.
fn power(
    kind: Kind,
    a: [f32; 4],
    b: [f32; 4],
    (out, into): ([f32; 4], [f32; 4]),
    span: f64,
) -> [[f64; 4]; 4] {
    let sign = match kind == Kind::Rotation && dot(a, b) < 0.0 {
        true => -1.0,
        false => 1.0,
    };
    let mut c = [[0.0; 4]; 4];
    for i in 0..4 {
        let (a, out) = (f64::from(a[i]), span * f64::from(out[i]));
        let (b, into) = (sign * f64::from(b[i]), sign * span * f64::from(into[i]));
        c[0][i] = a;
        c[1][i] = out;
        c[2][i] = 3.0 * (b - a) - 2.0 * out - into;
        c[3][i] = 2.0 * (a - b) + out + into;
    }
    c
}

fn eval(c: &[[f64; 4]; 4], s: f64) -> [f64; 4] {
    let mut out = [0.0; 4];
    for i in 0..4 {
        out[i] = c[0][i] + s * (c[1][i] + s * (c[2][i] + s * c[3][i]));
    }
    out
}

/// A channel's value at `pos` ticks in 16.16 fixed point, held before the first key
/// and after the last; and whether its segment there steps.
pub(crate) fn value_at(c: &Channel, pos: u64, seeded: Seeded) -> ([f32; 4], bool) {
    let keys = &c.keys;
    let after = keys.partition_point(|k| (k.tick as u64) << 16 <= pos);
    let Some(a) = after.checked_sub(1).map(|i| &keys[i]) else {
        return (keys[0].value, keys[0].interp == Interp::Step);
    };
    let steps = a.interp == Interp::Step;
    let start = (a.tick as u64) << 16;
    let Some(b) = keys.get(after).filter(|_| pos != start && !steps) else {
        return (a.value, steps);
    };
    interpolated!(c.kind, a, b, pos, start, seeded)
}

/// Both record curves and named channels take this exact sampling path.
pub(crate) fn value_from(
    kind: Kind,
    len: usize,
    mut key: impl FnMut(usize) -> Key,
    pos: u64,
    seeded: Seeded,
) -> ([f32; 4], bool) {
    let (mut lo, mut hi) = (0, len);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if (u64::from(key(mid).tick) << 16) <= pos {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let after = lo;
    let Some(a) = after.checked_sub(1).map(&mut key) else {
        let first = key(0);
        return (first.value, first.interp == Interp::Step);
    };
    let steps = a.interp == Interp::Step;
    let start = (a.tick as u64) << 16;
    if after == len || pos == start || steps {
        return (a.value, steps);
    }
    let b = key(after);
    interpolated!(kind, a, b, pos, start, seeded)
}

fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

/// `a` mixed toward `b` by `t`, in `f64` so no intermediate overflows: a rotation along
/// the shorter arc.
fn mix(kind: Kind, a: [f32; 4], b: [f32; 4], t: f64) -> [f32; 4] {
    match kind {
        Kind::Rotation => Quat::unpack(a).lerp(Quat::unpack(b), t as f32).pack(),
        _ => {
            let mut out = [0.0; 4];
            for i in 0..4 {
                let (a, b) = (f64::from(a[i]), f64::from(b[i]));
                out[i] = (a + (b - a) * t) as f32;
            }
            out
        }
    }
}

/// Values blended by their weights, which sum to more than zero, each with whether
/// its segment steps. Where every one steps, the heaviest's (the first of the
/// heaviest); a rotation by [`mean_rotation`]; any other kind averaged in `f64`.
pub(crate) fn blend(kind: Kind, values: &[([f32; 4], f32, bool)], seeded: Seeded) -> [f32; 4] {
    if let [(only, _, _)] = values {
        return *only;
    }
    let stepping = values.iter().all(|v| v.2);
    if stepping && (kind == Kind::Frame || !seeded!(seeded, StepAveraged)) {
        return heaviest(values);
    }
    if kind == Kind::Rotation && !seeded!(seeded, FirstSide) {
        return mean_rotation(values, seeded);
    }
    let total: f64 = values.iter().map(|v| f64::from(v.1)).sum();
    let mut sum = [0.0f64; 4];
    for (value, weight, _) in values {
        // A rotation on the side of the first: the seed's blend.
        let side = match kind == Kind::Rotation && dot(values[0].0, *value) < 0.0 {
            true => -f64::from(*weight),
            false => f64::from(*weight),
        };
        (0..4).for_each(|i| sum[i] += f64::from(value[i]) * side);
    }
    let v = [
        (sum[0] / total) as f32,
        (sum[1] / total) as f32,
        (sum[2] / total) as f32,
        (sum[3] / total) as f32,
    ];
    match kind {
        Kind::Rotation => Quat::unpack(v).normalize().pack(),
        _ => v,
    }
}

/// The heaviest value, the first of the heaviest.
fn heaviest(values: &[([f32; 4], f32, bool)]) -> [f32; 4] {
    let first = values[0];
    values
        .iter()
        .fold(first, |h, v| if v.1 > h.1 { *v } else { h })
        .0
}

/// Sweeps of Jacobi rotations the rotation mean takes: three clips converge in four.
const SWEEPS: usize = 6;

/// Eigenvalues nearer than this fraction of the larger are a tie, and give no mean.
const TIE: f64 = 1e-3;

/// A quaternion signed so that its largest component, the first of the largest, is
/// positive.
fn positive(q: [f32; 4]) -> [f32; 4] {
    let big = (1..4).fold(0, |j, i| if q[i].abs() > q[j].abs() { i } else { j });
    match q[big] < 0.0 {
        true => [-q[0], -q[1], -q[2], -q[3]],
        false => q,
    }
}

/// The mean of weighted rotations: the dominant eigenvector of `M = Σ w·q·qᵀ`, the
/// same rotation when any `q` is negated, and the same bits, signed by [`positive`];
/// it moves continuously with the weights wherever the largest eigenvalue is apart
/// from the next. `M` has the eigenvalues of the matrix `B = (√(wᵢwⱼ)·qᵢ·qⱼ)` of at
/// most three clips, and `B`'s eigenvector `u` gives `M`'s as `Σ √wᵢ·uᵢ·qᵢ`. `B` is
/// diagonalized by cyclic Jacobi rotations in `f64`, [`SWEEPS`] sweeps over its pairs
/// in a fixed order, passing a pair whose entry is at most 1e-12 of the trace (which
/// moves the mean by less than 2^-26).
///
/// Where the largest eigenvalue exceeds the next by less than [`TIE`] of itself there
/// is no mean, and the heaviest rotation is taken, the first of the heaviest, as for a
/// channel that steps. Two rotations at equal weights within about 0.06° of a half
/// turn apart are such a tie, and the mean jumps where it begins: no mean of rotations
/// is continuous everywhere.
fn mean_rotation(values: &[([f32; 4], f32, bool)], seeded: Seeded) -> [f32; 4] {
    let n = values.len();
    let (mut root, mut q) = ([0.0f64; 3], [[0.0f64; 4]; 3]);
    for (i, (value, weight, _)) in values.iter().enumerate() {
        root[i] = f64::from(*weight).sqrt();
        q[i] = [
            f64::from(value[0]),
            f64::from(value[1]),
            f64::from(value[2]),
            f64::from(value[3]),
        ];
    }
    let mut b = [[0.0f64; 3]; 3];
    for i in 0..n {
        for j in 0..n {
            let dot = q[i][0] * q[j][0] + q[i][1] * q[j][1] + q[i][2] * q[j][2] + q[i][3] * q[j][3];
            b[i][j] = root[i] * root[j] * dot;
        }
    }
    let trace = b[0][0] + b[1][1] + b[2][2];
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let sweeps = if seeded!(seeded, OneSweep) { 1 } else { SWEEPS };
    for _ in 0..sweeps {
        for (p, r) in [(0, 1), (0, 2), (1, 2)] {
            if r >= n || b[p][r].abs() <= 1e-12 * trace {
                continue;
            }
            // The rotation by `t = tan φ` that zeroes `b[p][r]`.
            let theta = (b[r][r] - b[p][p]) / (2.0 * b[p][r]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let (kp, kr) = (b[k][p], b[k][r]);
                (b[k][p], b[k][r]) = (c * kp - s * kr, s * kp + c * kr);
                let (kp, kr) = (v[k][p], v[k][r]);
                (v[k][p], v[k][r]) = (c * kp - s * kr, s * kp + c * kr);
            }
            let (rp, rr) = (b[p], b[r]);
            for k in 0..3 {
                b[p][k] = c * rp[k] - s * rr[k];
                b[r][k] = s * rp[k] + c * rr[k];
            }
            (b[p][r], b[r][p]) = (0.0, 0.0);
        }
    }
    let first = (1..n).fold(0, |j, i| if b[i][i] > b[j][j] { i } else { j });
    // `M`'s eigenvalues past `B`'s are zero.
    let mut second = 0.0f64;
    for (i, row) in b.iter().enumerate().take(n) {
        if i != first {
            second = second.max(row[i]);
        }
    }
    let gap = b[first][first] - second;
    if gap <= TIE * b[first][first] && !seeded!(seeded, NoTie) {
        return positive(heaviest(values));
    }
    let mut mean = [0.0f64; 4];
    for i in 0..n {
        let u = root[i] * v[i][first];
        for k in 0..4 {
            mean[k] += u * q[i][k];
        }
    }
    positive(
        Quat::unpack([
            mean[0] as f32,
            mean[1] as f32,
            mean[2] as f32,
            mean[3] as f32,
        ])
        .normalize()
        .pack(),
    )
}
