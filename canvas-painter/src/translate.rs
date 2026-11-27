use crate::dash::{CUT_LIMIT, Dash, Refusal};
use crate::gradient::{Definition, Kind, STOP_POINTS};
use crate::records::*;
use crate::shapes::{aliased, dot, polyline, zero_length};
use exact_canvas::{
    COMPOSITE,
    geom::Matrix,
    list::{Op, Record, records},
};
use exact_gpu_painter::*;
use std::{collections::HashMap, sync::Arc};

/// Points one canvas generation may hold and one callback may generate:
/// recorded path verbs, flattened and stroked outline vertices, clip copies
/// and gradient stop snapshots, each charged before it is allocated.
pub const RECORDING_POINTS: usize = 1 << 22;

#[derive(Debug, PartialEq, Eq)]
pub enum CanvasError {
    Malformed(String),
    Unsupported(&'static str),
    /// The recording needs more geometry than [`RECORDING_POINTS`].
    Exhausted(&'static str),
}

impl std::fmt::Display for CanvasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(reason) => write!(f, "cannot replay canvas recording: {reason}"),
            Self::Unsupported(call) => write!(f, "painter does not support {call}"),
            Self::Exhausted(what) => write!(
                f,
                "canvas recording exceeds the painter's {RECORDING_POINTS}-point budget at \
                 {what}; draw fewer or simpler paths per canvas"
            ),
        }
    }
}

impl std::error::Error for CanvasError {}

fn spent(what: &'static str) -> impl Fn(Exhausted) -> CanvasError {
    move |_| CanvasError::Exhausted(what)
}

/// Development-only work counted where it is done.
#[cfg(debug_assertions)]
#[derive(Clone, Debug, Default)]
pub(crate) struct Work {
    pub records: usize,
    pub operands: usize,
    pub path_verbs: usize,
}

macro_rules! count {
    ($ctx:expr, $field:ident, $amount:expr) => {{
        #[cfg(debug_assertions)]
        {
            $ctx.work.$field += $amount;
        }
    }};
}

#[derive(Clone, Copy, Debug)]
enum Verb {
    Move([f64; 2]),
    Line([f64; 2]),
    Quad([f64; 4]),
    Cubic([f64; 6]),
    Close,
}

impl Verb {
    fn points(self) -> usize {
        match self {
            Self::Close => 1,
            Self::Move(_) | Self::Line(_) => 1,
            Self::Quad(_) => 2,
            Self::Cubic(_) => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct StrokeKey {
    revision: u64,
    matrix: [f64; 4],
    width: f32,
    cap: LineCap,
    join: LineJoin,
    miter: f32,
    offset: f64,
}

/// A recorded path in canvas coordinates, with the device geometry of its
/// last fill and stroke shared by every draw until the path changes.
#[derive(Default)]
struct Geometry {
    verbs: Vec<Verb>,
    points: usize,
    revision: u64,
    fill: Option<(u64, Arc<Path>)>,
    stroke: Option<(StrokeKey, Dash, Arc<Path>)>,
}

impl Geometry {
    /// A segment or a closed subpath paints; a closed point draws its cap.
    fn painted(&self) -> bool {
        self.verbs.iter().any(|v| !matches!(v, Verb::Move(_)))
    }
}

#[derive(Clone, Copy)]
enum Paint {
    Solid([f32; 4]),
    Gradient(u32),
}

/// One clip, sharing the clips under it with every saved state.
struct ClipNode {
    path: Arc<Path>,
    rule: FillRule,
    parent: Option<Arc<ClipNode>>,
}

#[derive(Clone)]
struct State {
    matrix: Matrix,
    fill: Paint,
    stroke: Paint,
    style: StrokeStyle,
    dash: Dash,
    dash_offset: f64,
    alpha: f32,
    composite: &'static str,
    clip: Option<Arc<ClipNode>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            matrix: Matrix::IDENTITY,
            fill: Paint::Solid([0., 0., 0., 1.]),
            stroke: Paint::Solid([0., 0., 0., 1.]),
            style: StrokeStyle::default(),
            dash: Dash::default(),
            dash_offset: 0.,
            alpha: 1.,
            composite: "source-over",
            clip: None,
        }
    }
}

/// What a refused callback must put back. Paths and the saved-state stack
/// only grow or are cleared within a callback, so a length or the moved-out
/// original restores each.
enum Mark {
    Length(usize, usize),
    Cleared(Vec<Verb>, usize),
}

enum Undo {
    Defined(u32),
    Stop(u32, u64),
}

struct Journal {
    state: State,
    floor: usize,
    popped: Vec<State>,
    current: Mark,
    temporary: Mark,
    gradients: Vec<Undo>,
    retained: usize,
}

/// One canvas generation's translation state, kept between callbacks.
pub struct Context {
    size: [u32; 2],
    state: State,
    stack: Vec<State>,
    current: Geometry,
    temporary: Geometry,
    gradients: HashMap<u32, Definition>,
    /// Points held between callbacks: path verbs and gradient stops.
    retained: usize,
    #[cfg(debug_assertions)]
    pub(crate) work: Work,
}

/// One callback's translation: the list it builds and its point allowance.
struct Pass {
    list: PaintList,
    left: Allowance,
    journal: Journal,
}

fn transform(matrix: Matrix, op: Op) -> Result<Transform, CanvasError> {
    let t = matrix.operands().map(|x| x as f32);
    if t.into_iter().all(f32::is_finite) {
        Ok(Transform(t))
    } else {
        Err(malformed(op, "matrix exceeds the painter's finite range"))
    }
}

fn linear(m: Matrix) -> Matrix {
    let [a, b, c, d, _, _] = m.operands();
    Matrix::new(a, b, c, d, 0., 0.)
}

fn fill_rule(r: Record<'_>) -> Result<FillRule, CanvasError> {
    Ok([FillRule::NonZero, FillRule::EvenOdd][choice(r, 2)?])
}

impl Context {
    pub fn new(size: [u32; 2]) -> Result<Self, CanvasError> {
        if size.contains(&0) {
            return Err(CanvasError::Malformed("empty backing store".into()));
        }
        Ok(Self {
            size,
            state: State::default(),
            stack: vec![],
            current: Geometry::default(),
            temporary: Geometry::default(),
            gradients: HashMap::new(),
            retained: 0,
            #[cfg(debug_assertions)]
            work: Work::default(),
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    #[cfg(test)]
    pub(crate) fn stops(&self, id: u32) -> usize {
        self.gradients[&id].stops()
    }

    /// Translate one callback's ordered lists. A refusal leaves the context
    /// exactly as it was before the call.
    pub fn translate(&mut self, lists: &[&[u8]]) -> Result<PaintList, CanvasError> {
        let mut pass = Pass {
            list: PaintList::default(),
            left: Allowance(RECORDING_POINTS.saturating_sub(self.retained)),
            journal: Journal {
                state: self.state.clone(),
                floor: self.stack.len(),
                popped: vec![],
                current: Mark::Length(self.current.verbs.len(), self.current.points),
                temporary: Mark::Length(self.temporary.verbs.len(), self.temporary.points),
                gradients: vec![],
                retained: self.retained,
            },
        };
        // An outer level, so `reset` can restore the painter to no clip.
        pass.list.save();
        let result = self.reestablish(&mut pass).and_then(|()| {
            for bytes in lists {
                framed(bytes)?;
                for r in records(bytes).map_err(|e| CanvasError::Malformed(e.0))? {
                    self.record(&mut pass, r)?;
                }
            }
            Ok(())
        });
        match result {
            Ok(()) => Ok(pass.list),
            Err(error) => {
                self.rollback(pass.journal);
                Err(error)
            }
        }
    }

    fn rollback(&mut self, j: Journal) {
        self.state = j.state;
        self.stack.truncate(j.floor);
        self.stack.extend(j.popped.into_iter().rev());
        for (geometry, mark) in [
            (&mut self.current, j.current),
            (&mut self.temporary, j.temporary),
        ] {
            geometry.points = match mark {
                Mark::Length(n, points) => {
                    geometry.verbs.truncate(n);
                    points
                }
                Mark::Cleared(verbs, points) => {
                    geometry.verbs = verbs;
                    points
                }
            };
            geometry.revision += 1;
            geometry.fill = None;
            geometry.stroke = None;
        }
        for undo in j.gradients.into_iter().rev() {
            match undo {
                Undo::Defined(id) => {
                    self.gradients.remove(&id);
                }
                Undo::Stop(id, key) => {
                    if let Some(g) = self.gradients.get_mut(&id) {
                        g.remove(key);
                    }
                }
            }
        }
        self.retained = j.retained;
    }

    /// The painter starts each list unclipped: rebuild the saved clips.
    fn reestablish(&self, pass: &mut Pass) -> Result<(), CanvasError> {
        let mut below: Option<&Arc<ClipNode>> = None;
        for (level, state) in self.stack.iter().chain([&self.state]).enumerate() {
            let mut fresh = vec![];
            let mut node = state.clip.as_ref();
            while let Some(n) = node {
                if below.is_some_and(|b| Arc::ptr_eq(b, n)) {
                    break;
                }
                fresh.push(n);
                node = n.parent.as_ref();
            }
            for n in fresh.into_iter().rev() {
                clip(pass, n)?;
            }
            if level < self.stack.len() {
                pass.list.save();
            }
            below = state.clip.as_ref();
        }
        Ok(())
    }

    fn pop(&mut self, pass: &mut Pass) -> Option<State> {
        let state = self.stack.pop()?;
        if self.stack.len() < pass.journal.floor {
            pass.journal.floor = self.stack.len();
            pass.journal.popped.push(state.clone());
        }
        Some(state)
    }

    fn clear_path(&mut self, temporary: bool, pass: &mut Pass) {
        let (geometry, mark) = if temporary {
            (&mut self.temporary, &mut pass.journal.temporary)
        } else {
            (&mut self.current, &mut pass.journal.current)
        };
        self.retained -= geometry.points;
        if let Mark::Length(..) = mark {
            *mark = Mark::Cleared(std::mem::take(&mut geometry.verbs), geometry.points);
        } else {
            geometry.verbs.clear();
        }
        geometry.points = 0;
        geometry.revision += 1;
    }

    fn push_verb(
        &mut self,
        pass: &mut Pass,
        temporary: bool,
        verb: Verb,
    ) -> Result<(), CanvasError> {
        pass.left
            .take(verb.points())
            .map_err(spent("a path verb"))?;
        let geometry = if temporary {
            &mut self.temporary
        } else {
            &mut self.current
        };
        geometry.verbs.push(verb);
        geometry.points += verb.points();
        geometry.revision += 1;
        self.retained += verb.points();
        Ok(())
    }

    fn record(&mut self, pass: &mut Pass, r: Record<'_>) -> Result<(), CanvasError> {
        count!(self, records, 1);
        for x in r.operands() {
            count!(self, operands, 1);
            if !x.is_finite() {
                return Err(malformed(r.op, "non-finite operand"));
            }
        }
        let p = |i: usize| [r.at(i), r.at(i + 1)];
        let path2d = matches!(
            r.op,
            Op::PathMoveTo | Op::PathLineTo | Op::PathQuadTo | Op::PathCubicTo | Op::PathClose
        );
        match r.op {
            Op::Save => {
                self.stack.push(self.state.clone());
                pass.list.save();
            }
            Op::Restore => {
                if let Some(saved) = self.pop(pass) {
                    self.state = saved;
                    pass.list.restore();
                }
            }
            Op::Reset => {
                for _ in 0..=self.stack.len() {
                    pass.list.restore();
                }
                pass.list.save();
                self.state = State::default();
                while self.pop(pass).is_some() {}
                self.clear_path(false, pass);
                self.clear_path(true, pass);
                let [w, h] = self.size.map(|v| v as f32);
                erase(pass, Path::rect(0., 0., w, h));
            }
            Op::SetTransform => {
                self.state.matrix =
                    Matrix::new(r.at(0), r.at(1), r.at(2), r.at(3), r.at(4), r.at(5));
            }
            Op::FillColor => self.state.fill = Paint::Solid(color(r, 0)?),
            Op::StrokeColor => self.state.stroke = Paint::Solid(color(r, 0)?),
            Op::FillGradient => self.state.fill = Paint::Gradient(self.gradient(r)?),
            Op::StrokeGradient => self.state.stroke = Paint::Gradient(self.gradient(r)?),
            Op::LinearGradient | Op::RadialGradient | Op::ConicGradient => {
                let circle = |i| [r.at(i), r.at(i + 1), r.at(i + 2)];
                let kind = match r.op {
                    Op::LinearGradient => Kind::Linear {
                        from: p(1),
                        to: p(3),
                    },
                    Op::RadialGradient if r.at(3) >= 0. && r.at(6) >= 0. => Kind::Radial {
                        from: circle(1),
                        to: circle(4),
                    },
                    Op::RadialGradient => return Err(malformed(r.op, "negative gradient radius")),
                    _ => Kind::Conic {
                        angle: r.at(1),
                        center: p(2),
                    },
                };
                let id = object_id(r)?;
                if self.gradients.contains_key(&id) {
                    return Err(malformed(r.op, "gradient id already defined"));
                }
                self.gradients.insert(id, Definition::new(kind));
                pass.journal.gradients.push(Undo::Defined(id));
            }
            Op::ColorStop => {
                let at = r.at(1);
                if !(0. ..=1.).contains(&at) {
                    return Err(malformed(r.op, "expected a stop offset from zero to one"));
                }
                let (id, rgba) = (self.gradient(r)?, color(r, 2)?);
                pass.left
                    .take(2 * STOP_POINTS)
                    .map_err(spent("a gradient stop"))?;
                let key = self.gradients.get_mut(&id).expect("checked").add(at, rgba);
                self.retained += 2 * STOP_POINTS;
                pass.journal.gradients.push(Undo::Stop(id, key));
            }
            Op::LineWidth => self.state.style.width = positive(r)?,
            Op::LineCap => {
                self.state.style.cap =
                    [LineCap::Butt, LineCap::Round, LineCap::Square][choice(r, 3)?];
            }
            Op::LineJoin => {
                self.state.style.join =
                    [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel][choice(r, 3)?];
            }
            Op::MiterLimit => self.state.style.miter_limit = positive(r)?,
            Op::GlobalAlpha => {
                if !(0. ..=1.).contains(&r.at(0)) {
                    return Err(malformed(r.op, "expected alpha from zero to one"));
                }
                self.state.alpha = r.at(0) as f32;
            }
            Op::Composite => self.state.composite = COMPOSITE[choice(r, COMPOSITE.len())?],
            Op::LineDash => {
                self.state.dash = Dash::new(r.operands()).ok_or_else(|| {
                    malformed(
                        r.op,
                        "expected paired nonnegative dash lengths with a finite sum",
                    )
                })?;
            }
            Op::LineDashOffset => self.state.dash_offset = r.at(0),
            Op::BeginPath => self.clear_path(false, pass),
            Op::MoveTo | Op::PathMoveTo => self.push_verb(pass, path2d, Verb::Move(p(0)))?,
            Op::LineTo | Op::PathLineTo => self.push_verb(pass, path2d, Verb::Line(p(0)))?,
            Op::QuadTo | Op::PathQuadTo => {
                let q = [r.at(0), r.at(1), r.at(2), r.at(3)];
                self.push_verb(pass, path2d, Verb::Quad(q))?
            }
            Op::CubicTo | Op::PathCubicTo => {
                let c = std::array::from_fn(|i| r.at(i));
                self.push_verb(pass, path2d, Verb::Cubic(c))?
            }
            Op::ClosePath | Op::PathClose => self.push_verb(pass, path2d, Verb::Close)?,
            Op::Fill | Op::Stroke | Op::Clip | Op::FillPath | Op::StrokePath | Op::ClipPath => {
                let temporary = matches!(r.op, Op::FillPath | Op::StrokePath | Op::ClipPath);
                if self.state.matrix.invertible() {
                    self.paint_path(pass, r, temporary)?;
                }
                if temporary {
                    self.clear_path(true, pass);
                }
            }
            Op::FillRect | Op::StrokeRect | Op::ClearRect => self.rect(pass, r)?,
            // Metadata for the text and image draws, which are refused.
            Op::Font if r.len() < 9 => return Err(malformed(r.op, "fewer than nine operands")),
            Op::Image => {
                object_id(r)?;
            }
            Op::Font => {}
            Op::ShadowColor
            | Op::ShadowBlur
            | Op::ShadowOffset
            | Op::ImageSmoothing
            | Op::Pattern
            | Op::PatternTransform
            | Op::FillPattern
            | Op::StrokePattern
            | Op::FillText
            | Op::StrokeText
            | Op::DrawImage
            | Op::PutImageData => return Err(CanvasError::Unsupported(r.op.name())),
        }
        Ok(())
    }

    fn gradient(&self, r: Record<'_>) -> Result<u32, CanvasError> {
        let id = object_id(r)?;
        if self.gradients.contains_key(&id) {
            Ok(id)
        } else {
            Err(malformed(r.op, "gradient was not defined"))
        }
    }

    /// The recorded path as a painter path, each point mapped by `m`.
    fn materialize(&mut self, temporary: bool, m: Matrix, op: Op) -> Result<Path, CanvasError> {
        let geometry = if temporary {
            &self.temporary
        } else {
            &self.current
        };
        count!(self, path_verbs, geometry.verbs.len());
        let mut path = Path::new();
        let at = |x: f64, y: f64| {
            let (x, y) = m.apply(x, y);
            Ok::<_, CanvasError>((finite(op, x)?, finite(op, y)?))
        };
        for &v in &geometry.verbs {
            match v {
                Verb::Move([x, y]) => {
                    let (x, y) = at(x, y)?;
                    path.move_to(x, y);
                }
                Verb::Line([x, y]) => {
                    let (x, y) = at(x, y)?;
                    path.line_to(x, y);
                }
                Verb::Quad([a, b, x, y]) => {
                    let ((a, b), (x, y)) = (at(a, b)?, at(x, y)?);
                    path.quad_to(a, b, x, y);
                }
                Verb::Cubic([a, b, c, d, x, y]) => {
                    let ((a, b), (c, d), (x, y)) = (at(a, b)?, at(c, d)?, at(x, y)?);
                    path.cubic_to(a, b, c, d, x, y);
                }
                Verb::Close => {
                    path.close();
                }
            }
        }
        Ok(path)
    }

    /// The recorded path's device-space fill, shared until the path changes.
    fn filled(
        &mut self,
        pass: &mut Pass,
        temporary: bool,
        op: Op,
    ) -> Result<Arc<Path>, CanvasError> {
        let revision = self.geometry(temporary).revision;
        if let Some((at, path)) = &self.geometry(temporary).fill
            && *at == revision
        {
            return Ok(Arc::clone(path));
        }
        let path = self.materialize(temporary, Matrix::IDENTITY, op)?;
        let contours = path
            .flatten_within(Transform::identity(), &mut pass.left)
            .map_err(spent("a flattened path"))?;
        let device = Arc::new(polyline(&contours));
        self.geometry_mut(temporary).fill = Some((revision, Arc::clone(&device)));
        Ok(device)
    }

    /// The recorded path's stroke outline: user space is the canvas mapped by
    /// the inverse of the matrix's linear part, so a large translation never
    /// meets the points in `f32`.
    fn stroked(
        &mut self,
        pass: &mut Pass,
        temporary: bool,
        op: Op,
    ) -> Result<Arc<Path>, CanvasError> {
        let state = &self.state;
        let [a, b, c, d, _, _] = state.matrix.operands();
        let key = StrokeKey {
            revision: self.geometry(temporary).revision,
            matrix: [a, b, c, d],
            width: state.style.width,
            cap: state.style.cap,
            join: state.style.join,
            miter: state.style.miter_limit,
            offset: state.dash_offset,
        };
        if let Some((at, dash, path)) = &self.geometry(temporary).stroke
            && *at == key
            && dash.same(&state.dash)
        {
            return Ok(Arc::clone(path));
        }
        let m = linear(state.matrix);
        let t = transform(m, op)?;
        let inverse = m.invert().expect("an invertible matrix");
        let path = self.materialize(temporary, inverse, op)?;
        let device = Arc::new(polyline(&outline(&self.state, &path, t, &mut pass.left)?));
        let dash = self.state.dash.clone();
        self.geometry_mut(temporary).stroke = Some((key, dash, Arc::clone(&device)));
        Ok(device)
    }

    fn geometry(&self, temporary: bool) -> &Geometry {
        if temporary {
            &self.temporary
        } else {
            &self.current
        }
    }

    fn geometry_mut(&mut self, temporary: bool) -> &mut Geometry {
        if temporary {
            &mut self.temporary
        } else {
            &mut self.current
        }
    }

    fn paint_path(
        &mut self,
        pass: &mut Pass,
        r: Record<'_>,
        temporary: bool,
    ) -> Result<(), CanvasError> {
        match r.op {
            Op::Clip | Op::ClipPath => {
                let path = self.filled(pass, temporary, r.op)?;
                let node = Arc::new(ClipNode {
                    path,
                    rule: fill_rule(r)?,
                    parent: self.state.clip.take(),
                });
                clip(pass, &node)?;
                self.state.clip = Some(node);
                Ok(())
            }
            _ if !self.geometry(temporary).painted() => Ok(()),
            Op::Fill | Op::FillPath => {
                let rule = fill_rule(r)?;
                let path = self.filled(pass, temporary, r.op)?;
                self.draw(pass, path, rule, r.op)
            }
            _ => {
                let path = self.stroked(pass, temporary, r.op)?;
                self.draw(pass, path, FillRule::NonZero, r.op)
            }
        }
    }

    fn rect(&mut self, pass: &mut Pass, r: Record<'_>) -> Result<(), CanvasError> {
        if !self.state.matrix.invertible() {
            return Ok(());
        }
        let (x, y, w, h) = (f32_at(r, 0)?, f32_at(r, 1)?, f32_at(r, 2)?, f32_at(r, 3)?);
        if !(x + w).is_finite() || !(y + h).is_finite() {
            return Err(malformed(
                r.op,
                "rectangle exceeds the painter's finite range",
            ));
        }
        let path = if w != 0. && h != 0. {
            Path::rect(x, y, w, h)
        } else if r.op == Op::StrokeRect && (w != 0. || h != 0.) {
            let mut p = Path::new();
            p.move_to(x, y).line_to(x + w, y + h);
            p
        } else {
            return Ok(());
        };
        let t = transform(self.state.matrix, r.op)?;
        let contours = match r.op {
            Op::ClearRect => {
                let rows = aliased([x, y, w, h], t, self.size, &mut pass.left);
                erase(pass, rows.map_err(spent("a clear"))?);
                return Ok(());
            }
            Op::FillRect => path
                .flatten_within(t, &mut pass.left)
                .map_err(spent("a flattened rectangle"))?,
            _ => outline(&self.state, &path, t, &mut pass.left)?,
        };
        self.draw(pass, Arc::new(polyline(&contours)), FillRule::NonZero, r.op)
    }

    fn draw(
        &mut self,
        pass: &mut Pass,
        path: Arc<Path>,
        rule: FillRule,
        op: Op,
    ) -> Result<(), CanvasError> {
        let composite = match self.state.composite {
            "source-over" => CompositeOp::SourceOver,
            "destination-out" => CompositeOp::DestinationOut,
            "copy" => CompositeOp::Copy,
            other => return Err(CanvasError::Unsupported(other)),
        };
        // An empty outline from a nonempty path still erases under copy.
        if path.verbs().is_empty() && composite != CompositeOp::Copy {
            return Ok(());
        }
        let stroke = matches!(op, Op::Stroke | Op::StrokePath | Op::StrokeRect);
        let paint = if stroke {
            self.state.stroke
        } else {
            self.state.fill
        };
        let ink = match paint {
            Paint::Solid([r, g, b, a]) => {
                let mut a = a * self.state.alpha;
                if composite == CompositeOp::DestinationOut {
                    // The 8-bit source alpha is established before masking out the destination.
                    a = (a * 255.).round() / 255.;
                }
                Ink::Solid([r * a, g * a, b * a, a])
            }
            Paint::Gradient(id) => {
                let inverse = self.state.matrix.invert().expect("an invertible matrix");
                let gradient = self.gradients.get_mut(&id).expect("defined when selected");
                let shade = gradient
                    .paint(inverse, self.state.alpha, &mut pass.left)
                    .map_err(spent("a gradient stop snapshot"))?;
                Ink::Shaded(Arc::new(shade))
            }
        };
        pass.list.0.push(PainterCommand::Draw {
            path,
            rule,
            ink,
            op: composite,
        });
        Ok(())
    }
}

/// Clears ignore paint, alpha and compositing: erase what the path covers.
fn erase(pass: &mut Pass, path: Path) {
    pass.list.0.push(PainterCommand::Draw {
        path: Arc::new(path),
        rule: FillRule::NonZero,
        ink: Ink::Solid([1.; 4]),
        op: CompositeOp::DestinationOut,
    });
}

fn clip(pass: &mut Pass, node: &ClipNode) -> Result<(), CanvasError> {
    let points = node.path.verbs().len();
    pass.left.take(points).map_err(spent("a clip"))?;
    pass.list
        .clip((*node.path).clone(), node.rule, Transform::identity());
    Ok(())
}

/// A stroke's device outline, dashed when the state has a dash list.
fn outline(
    state: &State,
    path: &Path,
    t: Transform,
    left: &mut Allowance,
) -> Result<Vec<Contour>, CanvasError> {
    if state.dash.active() {
        return state
            .dash
            .stroke(path, state.style, t, state.dash_offset, left)
            .map_err(|refusal| match refusal {
                Refusal::Transitions => CanvasError::Unsupported("setLineDash stroke complexity"),
                Refusal::Exhausted => CanvasError::Exhausted("a dashed stroke outline"),
            });
    }
    let centerline = path
        .user_contours_within(t, left)
        .map_err(spent("a stroke centerline"))?;
    let (centerline, dots) = zero_length(centerline);
    let spent = spent("a stroke outline");
    let mut outline = stroke_within(centerline, state.style, t, left).map_err(&spent)?;
    for p in dots {
        outline.extend(dot(p, state.style, t, left).map_err(&spent)?);
    }
    Ok(outline)
}

const _: () = assert!(CUT_LIMIT < RECORDING_POINTS);
