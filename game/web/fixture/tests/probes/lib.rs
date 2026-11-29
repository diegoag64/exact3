//! Check-only wasm probe game that exercises render-core, 2D and receipt-overflow refusals.
use exact_game_2d::{Shape, Sprites};
use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_game_web::{Renderer, WebGame};

#[derive(Clone, Copy, Debug, Default, Data)]
pub struct Args {
    pub bodies: u32,
    pub rest: bool,
    pub panic_at: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct ProbeMode(u64);

#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "Receipt")]
struct ProbeContent(u32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct ProbeDraw;

#[derive(Clone, Copy, Debug, PartialEq)]
struct OverflowDraw;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct FirstColumn;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct ReceiptColumn(u32);

#[derive(Clone)]
struct WrongColumn;

impl Component for WrongColumn {
    const ID: u64 = ReceiptColumn::ID;
    const LIST: ListId = ReceiptColumn::LIST;
    const INDEX: u32 = ReceiptColumn::INDEX;
    const CLASS: Class = Class::Saved;
    const LISTED: Listed = Listed::by_the_list_macro();
}
impl Stored for WrongColumn {}

components! {
    saved: [FirstColumn, ReceiptColumn],
    resources: [ProbeMode, ProbeContent],
    looks: [ProbeDraw, OverflowDraw],
}

const SHADER: &str = r#"@vertex
fn vertex(@location(0) corner: vec2f) -> @builtin(position) vec4f {
    return vec4f(corner, 0.0, 1.0);
}
@fragment
fn fragment() -> @location(0) vec4f {
    return vec4f(1.0, 1.0, 1.0, 1.0);
}
"#;

const LONG_NAME: &str = concat!(
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
    "overflow_producer_0123456789_0123456789_0123456789",
);

struct DrawProbe<L> {
    name: &'static str,
    active: bool,
    quad: Option<GeometryId>,
    pipeline: Option<PipelineId>,
    _look: std::marker::PhantomData<L>,
}

impl<L> DrawProbe<L> {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            active: false,
            quad: None,
            pipeline: None,
            _look: std::marker::PhantomData,
        }
    }
}

impl<L: Look> Producer for DrawProbe<L> {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name(self.name);
        r.look::<L>();
        r.shader(SHADER);
        let layout = [VertexFormat::Float32x2];
        let mut vertices = Vec::with_capacity(48);
        for [x, y] in [
            [0.0f32, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
        ] {
            vertices.extend_from_slice(&x.to_le_bytes());
            vertices.extend_from_slice(&y.to_le_bytes());
        }
        self.quad = Some(r.geometry(&layout, vertices, None));
        self.pipeline =
            Some(r.pipeline(Pipeline::new(Role::Color, "vertex", &layout).fragment("fragment")));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, look) in changes.of::<L>() {
            if look.is_some() {
                self.active = true;
                out.set(owner, 0, Draw::new(0));
            } else {
                self.active = false;
                out.remove(owner, 0);
            }
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        if self.active {
            pass.draw(Batch::new(self.pipeline.unwrap(), self.quad.unwrap()).range(0, 99));
        }
    }

    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

pub struct Probe;

impl Game for Probe {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(list())
            .computed::<ProbeContent, Args>(|_| ProbeContent(7))
    }

    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(ProbeMode(0));
        let entity = w.spawn(Transform(Pose::IDENTITY));
        match args.panic_at {
            104 => {
                w.get::<WrongColumn>(entity);
            }
            105 => {
                w.require::<ReceiptColumn>(entity);
            }
            _ => {}
        }
    }

    fn tick(w: &mut World, _: &Input, args: &Args) {
        if args.panic_at == 102 {
            panic!("{}tail-fix", "λ".repeat(550));
        }
        w.resource_mut::<ProbeMode>().0 = args.panic_at;
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each_always::<Transform>(w, |_, _, out| {
            let mode = w.resource::<ProbeMode>().0;
            if mode == 100 {
                out.look(ProbeDraw);
            } else if mode == 101 {
                out.look(Shape::circle(-1e-30, [255; 4]));
            } else if mode == 103 {
                out.look(OverflowDraw);
            }
        });
    }

    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

impl WebGame for Probe {
    fn producers(r: &mut Renderer) {
        r.add(Sprites::without_atlas().shapes());
        r.add(DrawProbe::<ProbeDraw>::new("probe"));
        r.add(DrawProbe::<OverflowDraw>::new(LONG_NAME));
    }
    fn identity() -> Identity {
        Identity {
            logic: 0x7072_6f62_6501,
            content: 0,
        }
    }
}

exact_game_web::export!(Probe);

exact_game_web_store::export!();
