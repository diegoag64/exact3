//! The library: a game's clips and blend spaces, by id and by name.

use crate::blend::Weights;
use crate::clip::{Clip, ClipError};
use crate::{seeded, Seeded};
use exact_game_core::data::{
    self, shared_sort_by, DecodeError, Hasher, Reader, Shape, Shared, Writer,
};
use exact_game_core::Data;
use std::rc::Rc;

/// A name's whole 64-bit hash: what an id is.
fn hash(name: &str) -> u64 {
    let mut hash = Hasher::new();
    hash.bytes(name.as_bytes());
    hash.finish()
}

/// A clip, as a save names it: its name's 64-bit hash, so the same clip has the same
/// id in every library that holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
#[data(name = "clips.ClipId")]
pub struct ClipId(pub u64);

impl ClipId {
    /// The id of the clip named `name`.
    pub fn of(name: &str) -> ClipId {
        ClipId(hash(name))
    }
}

/// A blend space, as a save names it: its name's 64-bit hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
#[data(name = "clips.SpaceId")]
pub struct SpaceId(pub u64);

impl SpaceId {
    /// The id of the blend space named `name`.
    pub fn of(name: &str) -> SpaceId {
        SpaceId(hash(name))
    }
}

/// A clip at a point of a blend space.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "clips.Point")]
pub struct Point {
    pub at: [f32; 2],
    pub clip: ClipId,
}

/// Clips at points over one parameter or two. Over one, a parameter's weights are
/// by the segment that encloses it; over two, by the triangle. A parameter outside
/// takes the nearest end, or the triangle it is least outside, clamped.
#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "clips.Space")]
pub struct Space {
    #[data(owned)]
    name: String,
    #[data(owned)]
    points: Vec<Point>,
    /// Empty over one parameter.
    #[data(owned)]
    triangles: Vec<[u32; 3]>,
}

/// The least a triangle's twice-area may be, as a fraction of its longest edge
/// squared: thinner, and its weights move too fast to be read.
const THINNEST: f64 = 1e-6;

impl Space {
    /// A space over one parameter: clips at increasing values of it.
    pub fn line(name: &str, points: &[(f32, ClipId)]) -> Space {
        let points: Vec<_> = points.iter().map(|(x, clip)| ([*x, 0.0], *clip)).collect();
        Space::plane(name, &points, &[])
    }

    /// A space over two parameters: clips at points, and triangles of them by index.
    pub fn plane(name: &str, points: &[([f32; 2], ClipId)], triangles: &[[u32; 3]]) -> Space {
        let points = points.iter().map(|&(at, clip)| Point { at, clip });
        Space {
            name: name.to_owned(),
            points: points.collect(),
            triangles: triangles.to_vec(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The weights of a parameter, computed in `f64`: never negative, and summing to
    /// one. Refused when the parameter is not finite.
    pub(crate) fn weights(&self, param: [f32; 2], seeded: Seeded) -> Result<Weights, ClipError> {
        if !param.iter().all(|x| x.is_finite()) {
            return Err(ClipError(format!(
                "blend space `{}` at {param:?}: give it a finite parameter",
                self.name
            )));
        }
        let (p, clamped) = (&self.points, !seeded!(seeded, Extrapolates));
        let at = |i: u32| {
            let a = p[i as usize].at;
            [f64::from(a[0]), f64::from(a[1])]
        };
        let param = [f64::from(param[0]), f64::from(param[1])];
        let (corners, mut l) = if self.triangles.is_empty() {
            let after = p.partition_point(|q| f64::from(q.at[0]) <= param[0]);
            let after = after.clamp(1, p.len().max(2) - 1) as u32;
            if p.len() == 1 {
                ([0; 3], [1.0, 0.0, 0.0])
            } else {
                let (a, b) = (at(after - 1)[0], at(after)[0]);
                let t = (param[0] - a) / (b - a);
                ([after - 1, after, after], [1.0 - t, t, 0.0])
            }
        } else {
            // The first triangle that holds the parameter, or the one it is least outside.
            let mut best = ([0; 3], [f64::NEG_INFINITY; 3]);
            let least = |l: &[f64; 3]| l[0].min(l[1]).min(l[2]);
            for t in &self.triangles {
                let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
                let area = twice_area(a, b, c);
                let lb = twice_area(a, param, c) / area;
                let lc = twice_area(a, b, param) / area;
                let l = [1.0 - lb - lc, lb, lc];
                if least(&l) > least(&best.1) {
                    best = (*t, l);
                }
                if least(&l) >= 0.0 {
                    break;
                }
            }
            best
        };
        if clamped {
            l = [l[0].max(0.0), l[1].max(0.0), l[2].max(0.0)];
            let sum = l[0] + l[1] + l[2];
            if !(sum > 0.0 && sum.is_finite()) {
                crate::refusal::space_weights(
                    self.name.clone(),
                    l[0],
                    l[1],
                    l[2],
                    param[0],
                    param[1],
                );
            }
            l = [l[0] / sum, l[1] / sum, l[2] / sum];
        }
        Ok(Weights {
            clips: [
                p[corners[0] as usize].clip,
                p[corners[1] as usize].clip,
                p[corners[2] as usize].clip,
            ],
            weights: [l[0] as f32, l[1] as f32, l[2] as f32],
        })
    }

    fn check(&self, has: impl Fn(ClipId) -> bool) -> Result<(), ClipError> {
        let refuse = |what: &str| Err(ClipError(format!("blend space `{}`: {what}", self.name)));
        let finite = |p: &Point| p.at.iter().all(|x| x.is_finite());
        if self.points.is_empty() || !self.points.iter().all(finite) {
            return refuse("give it at least one point, at finite coordinates");
        }
        if let Some(p) = self.points.iter().find(|p| !has(p.clip)) {
            return refuse(&format!("{:?} is in no clip of the library", p.clip));
        }
        if self.triangles.is_empty() {
            let line = self.points.iter().all(|p| p.at[1].to_bits() == 0);
            let rising = self.points.windows(2).all(|p| p[0].at[0] < p[1].at[0]);
            return match line && rising {
                true => Ok(()),
                false => refuse("over one parameter, points are at increasing values"),
            };
        }
        for t in &self.triangles {
            if t.iter().any(|i| *i as usize >= self.points.len()) {
                return refuse(&format!("triangle {t:?} names a point it does not have"));
            }
            let pt = |i: u32| {
                let a = self.points[i as usize].at;
                [f64::from(a[0]), f64::from(a[1])]
            };
            let (a, b, c) = (pt(t[0]), pt(t[1]), pt(t[2]));
            let edge = |p: [f64; 2], q: [f64; 2]| {
                let d = [p[0] - q[0], p[1] - q[1]];
                d[0] * d[0] + d[1] * d[1]
            };
            let longest = edge(a, b).max(edge(b, c)).max(edge(c, a));
            if twice_area(a, b, c).abs() <= THINNEST * longest {
                return refuse(&format!(
                    "triangle {t:?} is too thin to weigh by (twice its area is at most \
                     {THINNEST} of its longest edge squared); move a point"
                ));
            }
        }
        Ok(())
    }
}

/// Twice a triangle's signed area.
fn twice_area(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

/// What a library holds: its clips in increasing id, then its spaces in increasing id.
#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "clips.Contents")]
struct Contents {
    #[data(owned)]
    clips: Vec<Clip>,
    #[data(owned)]
    spaces: Vec<Space>,
}

/// A game's clips and blend spaces, each with an id and a name. It is inserted as a
/// content resource at setup and never written, so its digest is computed once and
/// saves and checkpoints hold none of its bytes.
#[derive(Clone)]
pub struct Library {
    contents: Shared<Contents>,
    /// The ids of its clips and of its spaces, in increasing order.
    ids: Rc<(Vec<ClipId>, Vec<SpaceId>)>,
    digest: u64,
    #[cfg(debug_assertions)]
    seeded: Seeded,
    /// Where [`Seeded::PhaseOutside`] keeps the phases it hides: by entity index.
    #[cfg(debug_assertions)]
    pub(crate) outside: Rc<std::cell::RefCell<std::collections::BTreeMap<u32, u32>>>,
}

/// Names refused: two the same, or two whose ids are the same.
fn distinct<I: Ord + Copy + std::fmt::Debug>(
    what: &str,
    named: &mut [(I, &str)],
) -> Result<Vec<I>, ClipError> {
    shared_sort_by(named, |a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
    if let Some(w) = named.windows(2).find(|w| w[0].0 == w[1].0) {
        let ((id, a), b) = (w[0], w[1].1);
        return Err(ClipError(match a == b {
            true => format!("two {what} are named `{a}`; rename one"),
            false => format!("{what} `{a}` and `{b}` have one id, {id:?}; rename one"),
        }));
    }
    Ok(named.iter().map(|n| n.0).collect())
}

impl Library {
    /// A library of clips and blend spaces, in any order. Refused when two clips or
    /// two spaces share a name or an id, or a space names a clip it does not hold.
    pub fn new(clips: Vec<Clip>, spaces: Vec<Space>) -> Result<Library, ClipError> {
        Library::of(Contents { clips, spaces })
    }

    fn of(mut contents: Contents) -> Result<Library, ClipError> {
        shared_sort_by(&mut contents.clips, |a, b| a.id().cmp(&b.id()));
        shared_sort_by(&mut contents.spaces, |a, b| {
            SpaceId::of(&a.name).cmp(&SpaceId::of(&b.name))
        });
        let mut clips: Vec<_> = contents.clips.iter().map(|c| (c.id(), c.name())).collect();
        let clips = distinct("clips", &mut clips)?;
        let spaces = contents.spaces.iter();
        let mut spaces: Vec<_> = spaces.map(|s| (SpaceId::of(&s.name), &*s.name)).collect();
        let spaces = distinct("blend spaces", &mut spaces)?;
        for space in &contents.spaces {
            space.check(|id| clips.binary_search(&id).is_ok())?;
        }
        let mut hash = Hasher::new();
        hash.bytes(&data::encode(&contents));
        Ok(Library {
            digest: hash.finish(),
            contents: Shared::new(contents),
            ids: Rc::new((clips, spaces)),
            #[cfg(debug_assertions)]
            seeded: crate::UNSEEDED,
            #[cfg(debug_assertions)]
            outside: Rc::default(),
        })
    }

    /// The same library, broken on purpose: its digest and encoding are unchanged.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seeded(mut self, seeded: Seeded) -> Library {
        self.seeded = seeded;
        self
    }

    pub(crate) fn seed(&self) -> Seeded {
        #[cfg(debug_assertions)]
        let seed = self.seeded;
        #[cfg(not(debug_assertions))]
        let seed = crate::UNSEEDED;
        seed
    }

    /// The digest of its canonical encoding: what a game passes as its content's
    /// digest in `Identity`.
    pub fn digest(&self) -> u64 {
        self.digest
    }

    /// The clip of a name, when the library holds it: a clip of another name with the
    /// same id is not it.
    pub fn id(&self, name: &str) -> Option<ClipId> {
        let id = ClipId::of(name);
        let i = self.ids.0.binary_search(&id).ok()?;
        let named = self.contents.clips[i].name() == name || seeded!(self.seed(), IdAlone);
        named.then_some(id)
    }

    /// The clip of an id.
    ///
    /// # Panics
    /// When the id is of no clip here.
    #[track_caller]
    pub fn clip(&self, id: ClipId) -> &Clip {
        match self.ids.0.binary_search(&id) {
            Ok(i) => &self.contents.clips[i],
            Err(_) => crate::refusal::no_clip(id.0, self.ids.0.len()),
        }
    }

    /// The blend space of a name, when the library holds it: a space of another name
    /// with the same id is not it.
    pub fn space_id(&self, name: &str) -> Option<SpaceId> {
        let id = SpaceId::of(name);
        let i = self.ids.1.binary_search(&id).ok()?;
        let named = self.contents.spaces[i].name == name || seeded!(self.seed(), IdAlone);
        named.then_some(id)
    }

    /// The blend space of an id.
    ///
    /// # Panics
    /// When the id is of no space here.
    #[track_caller]
    pub fn space(&self, id: SpaceId) -> &Space {
        match self.ids.1.binary_search(&id) {
            Ok(i) => &self.contents.spaces[i],
            Err(_) => crate::refusal::no_space(id.0, self.ids.1.len()),
        }
    }

    /// A blend space's weights at a parameter, refused when it is not finite.
    pub fn weights(&self, space: SpaceId, param: [f32; 2]) -> Result<Weights, ClipError> {
        self.space(space).weights(param, self.seed())
    }
}

impl Data for Library {
    fn encode(&self, w: &mut Writer) {
        self.contents.encode(w);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let at = r.position();
        let refused = |_| DecodeError::Invalid {
            at,
            what: "a library `Library::new` accepts",
        };
        Library::of(Contents::decode(r)?).map_err(refused)
    }
    fn shape() -> Shape {
        Contents::shape()
    }
}

impl data::Named for Library {
    const NAME: &'static str = "clips.Library";
}
