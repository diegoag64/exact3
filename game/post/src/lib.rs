//! Typed full-screen effects a view declares in the order they run.
//!
//! An effect function receives linear-light colour and returns linear-light
//! colour. The wrapper applies the exact piecewise sRGB transfer once on entry to
//! a chain and once on exit. An identity chain therefore preserves every stored
//! colour byte.

#![forbid(unsafe_code)]

use exact_game_core::data::Data;
use exact_game_core::{components, Look, Owner, Tick, ViewTick};
use exact_game_derive::Data;
use exact_game_render_core::{
    validate_shader, Batch, Changes, Draw, EffectReport, GeometryId, OrderedChange, Pass,
    PassTarget, Pipeline, PipelineId, Producer, Records, Registrar, Reported, Role, Sampled,
    ScheduledPass, ShaderSnippet, VertexFormat, ViewMath,
};
pub use exact_game_render_core::{FieldBlend as ParameterKind, SnippetField};

const SLOTS: usize = 8;
const PAYLOAD_BYTES: usize = SLOTS * 16 * 2 + 16;
/// What an effect samples: the scene's own target for the first effect, then
/// the two linear targets in turn.
const SOURCES: [&str; 3] = ["post.scene", "post.a", "post.b"];

/// A behaviour broken on purpose, for a check to refuse (development builds).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostSeed {
    /// A parameter update drops the chain's colour transfers.
    TransfersDropped,
    /// The targets between effects are 8-bit, as the scene's.
    NarrowTargets,
    /// Every declaration, at any depth, is namespaced wherever its name is
    /// spelled, members and fields included.
    Unscoped,
}

/// The values an effect function reads. Calls append fields in the record's
/// declaration order; `step` fields retain the older tick until phase one.
#[derive(Default)]
pub struct Parameters {
    values: Vec<[f32; 4]>,
}

impl Parameters {
    fn push(&mut self, value: [f32; 4]) {
        assert!(
            self.values.len() < SLOTS,
            "an effect has at most eight parameter fields"
        );
        self.values.push(value);
    }

    pub fn f32(&mut self, value: f32) {
        self.push([value, 0.0, 0.0, 0.0]);
    }

    pub fn colour(&mut self, value: [u8; 4]) {
        self.push(value.map(|v| v as f32 / 255.0));
    }

    pub fn step(&mut self, value: u32) {
        self.push([value as f32, 0.0, 0.0, 0.0]);
    }
}

/// Typed parameters and one WGSL function named `effect` over the fixed post
/// interface. The type is also a view-local look so `ViewPost::post` can declare it.
///
/// The function's module is private to the effect: its functions, structs,
/// aliases and module-scope `const`, `override` and `var` are namespaced. A
/// function's parameter or local named like one of those is refused at
/// registration (E0276): rename one.
pub trait Effect: Look + Data {
    const NAME: &'static str;
    const WGSL: &'static str;
    const FIELDS: &'static [SnippetField];
    fn parameters(&self, out: &mut Parameters);
}

/// Adds post declarations to the per-view function.
pub trait ViewPost {
    /// Appends one effect. Repeated effect types remain distinct.
    fn post<E: Effect>(&mut self, effect: E);
}

impl ViewPost for ViewTick<'_> {
    fn post<E: Effect>(&mut self, effect: E) {
        self.ordered_instance("exact.post").look(effect);
    }
}

/// Darkens the edge outside `radius`, over `softness`, by `strength`.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Vignette {
    pub strength: f32,
    pub radius: f32,
    pub softness: f32,
    pub colour: [u8; 4],
}

impl Default for Vignette {
    fn default() -> Self {
        Self {
            strength: 0.0,
            radius: 0.72,
            softness: 0.28,
            colour: [0, 0, 0, 255],
        }
    }
}

/// Colour grading in linear colour: exposure, contrast, saturation, lift, gain.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Grade {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub lift: f32,
    pub gain: f32,
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            lift: 0.0,
            gain: 1.0,
        }
    }
}

/// No tone mapping, the `x/(1+x)` Reinhard curve, or the fitted Filmic curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum ToneCurve {
    #[default]
    None,
    Reinhard,
    Filmic,
}

impl ToneCurve {
    /// The curve's scalar definition, used by reports and reference checks.
    pub fn map(self, x: f32) -> f32 {
        match self {
            Self::None => x,
            Self::Reinhard => x / (1.0 + x),
            Self::Filmic => {
                ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
            }
        }
    }
}

/// Selects a tone curve. The selection is stepped at the newer tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct ToneMap {
    pub curve: ToneCurve,
}

/// Colours pixels beside a scene-depth discontinuity.
///
/// Outline sees geometry registered for a depth-only pass. Geometry with no such
/// pipeline, including sprites, contributes no depth and is left unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Outline {
    pub width: f32,
    pub colour: [u8; 4],
    pub threshold: f32,
}

impl Default for Outline {
    fn default() -> Self {
        Self {
            width: 1.0,
            colour: [0, 0, 0, 255],
            threshold: 0.01,
        }
    }
}

mod vignette_component {
    use super::*;
    components! { looks: [Vignette], }
}
mod grade_component {
    use super::*;
    components! { looks: [Grade], }
}
mod tone_map_component {
    use super::*;
    components! { looks: [ToneMap], }
}
mod outline_component {
    use super::*;
    components! { looks: [Outline], }
}

pub use grade_component::list as grade_list;
pub use outline_component::list as outline_list;
pub use tone_map_component::list as tone_map_list;
pub use vignette_component::list;

impl Effect for Vignette {
    const NAME: &'static str = "vignette";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let aspect = size.x / size.y;
    let q = (point - vec2f(0.5)) * vec2f(aspect, 1.0);
    let edge = smoothstep(p[1].x - p[2].x, p[1].x, length(q));
    return mix(colour, vec4f(p[3].rgb, colour.a), edge * clamp(p[0].x, 0.0, 1.0));
}"#;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "strength",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "radius",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "softness",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "colour",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.strength);
        out.f32(self.radius);
        out.f32(self.softness);
        out.colour(self.colour);
    }
}

impl Effect for Grade {
    const NAME: &'static str = "grade";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    var c = colour.rgb * exp2(p[0].x);
    c = (c - vec3f(0.5)) * p[1].x + vec3f(0.5);
    let luma = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    c = mix(vec3f(luma), c, p[2].x);
    return vec4f((c + vec3f(p[3].x)) * p[4].x, colour.a);
}"#;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "exposure",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "contrast",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "saturation",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "lift",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "gain",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.exposure);
        out.f32(self.contrast);
        out.f32(self.saturation);
        out.f32(self.lift);
        out.f32(self.gain);
    }
}

impl Effect for ToneMap {
    const NAME: &'static str = "tone-map";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let mode = u32(p[0].x);
    let r = colour.rgb / (vec3f(1.0) + colour.rgb);
    let f = clamp((colour.rgb * (2.51 * colour.rgb + vec3f(0.03))) / (colour.rgb * (2.43 * colour.rgb + vec3f(0.59)) + vec3f(0.14)), vec3f(0.0), vec3f(1.0));
    return vec4f(select(select(colour.rgb, r, mode == 1u), f, mode == 2u), colour.a);
}"#;
    const FIELDS: &'static [SnippetField] = &[SnippetField {
        name: "curve",
        blend: ParameterKind::Step,
    }];
    fn parameters(&self, out: &mut Parameters) {
        out.step(match self.curve {
            ToneCurve::None => 0,
            ToneCurve::Reinhard => 1,
            ToneCurve::Filmic => 2,
        });
    }
}

impl Effect for Outline {
    const NAME: &'static str = "outline";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let edge = select(0.0, 1.0, depth.w > p[2].x && p[0].x > 0.0);
    return mix(colour, vec4f(p[1].rgb, colour.a), edge);
}"#;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "width",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "colour",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "threshold",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.width);
        out.colour(self.colour);
        out.f32(self.threshold);
    }
}

struct Entry {
    id: u64,
    name: &'static str,
    pipelines: Option<[PipelineId; 6]>,
    snippet: ShaderSnippet,
    look: fn(&mut Registrar<'_>),
    encode: fn(&ShaderSnippet, &OrderedChange<'_>, bool) -> Option<Vec<u8>>,
}

impl Entry {
    fn new<E: Effect>() -> Self {
        Self {
            id: E::ID,
            name: E::NAME,
            pipelines: None,
            snippet: ShaderSnippet::new::<E>(E::NAME, E::WGSL, E::FIELDS),
            look: |r| r.look::<E>(),
            encode: |snippet, change, starts_over| {
                let (now, before) = change.pair::<E>()?;
                Some(encoded(
                    snippet,
                    if starts_over {
                        now
                    } else {
                        before.unwrap_or(now)
                    },
                    now,
                ))
            },
        }
    }
}

fn encoded<E: Effect>(snippet: &ShaderSnippet, before: &E, now: &E) -> Vec<u8> {
    let (mut a, mut b) = (Parameters::default(), Parameters::default());
    before.parameters(&mut a);
    now.parameters(&mut b);
    assert_eq!(
        a.values.len(),
        E::FIELDS.len(),
        "effect `{}` must classify every parameter field",
        E::NAME
    );
    assert_eq!(
        a.values.len(),
        b.values.len(),
        "an effect's fields are fixed"
    );
    let mut bytes = snippet.pack::<SLOTS>(&a.values, &b.values);
    bytes.extend([0u8; 12]);
    bytes
}

impl Entry {
    fn register(&mut self, r: &mut Registrar<'_>, number: usize, source: &mut String, seed: bool) {
        (self.look)(r);
        let function = format!("post_{number}_effect");
        source.push_str(&match seed {
            #[cfg(debug_assertions)]
            true => self.snippet.assemble_seeded(format!("post_{number}")),
            _ => self.snippet.assemble(format!("post_{number}")),
        });
        source.push_str(&shader_stage(number, &function));
        // One pipeline for each source and each target format: an even index
        // draws into the view, an odd one into a linear target.
        self.pipelines = Some(std::array::from_fn(|n| {
            let pipeline = Pipeline::new(Role::Color, "post_vertex", &[VertexFormat::Float32])
                .fragment(format!("post_fragment_{number}"))
                .depth_write(false)
                .samples(0, SOURCES[n / 2], Sampled::Color)
                .samples(1, "post.depth", Sampled::Depth);
            r.pipeline(if n % 2 == 1 {
                pipeline.linear()
            } else {
                pipeline
            })
        }));
    }

    fn bytes(&self, change: &OrderedChange<'_>, starts_over: bool) -> Option<Vec<u8>> {
        (self.encode)(&self.snippet, change, starts_over)
    }

    fn pipelines(&self) -> [PipelineId; 6] {
        self.pipelines.expect("an effect registered")
    }

    fn report(&self, bytes: &[u8], phase: f32) -> EffectReport {
        EffectReport {
            name: self.name,
            parameters: self.snippet.blend::<SLOTS>(bytes, phase),
        }
    }
}

fn shader_stage(number: usize, function: &str) -> String {
    format!(
        r#"
@fragment fn post_fragment_{number}(in: PostVertex) -> @location(0) vec4f {{
    let at = in.position;
    let raw = post_payloads[in.payload];
    var values: array<vec4f, 8>;
    for (var i = 0u; i < 8u; i++) {{
        let step = (raw.stepped.x & (1u << i)) != 0u;
        values[i] = select(mix(raw.before[i], raw.now[i], exact_globals.phase), raw.before[i], step && exact_globals.phase < 1.0);
    }}
    let pixel = vec2i(at.xy);
    let limit = vec2i(exact_globals.viewport) - vec2i(1);
    let centre = textureLoad(post_depth, clamp(pixel, vec2i(0), limit), 0);
    let left = textureLoad(post_depth, clamp(pixel - vec2i(i32(max(values[0].x, 1.0)), 0), vec2i(0), limit), 0);
    let right = textureLoad(post_depth, clamp(pixel + vec2i(i32(max(values[0].x, 1.0)), 0), vec2i(0), limit), 0);
    let up = textureLoad(post_depth, clamp(pixel - vec2i(0, i32(max(values[0].x, 1.0))), vec2i(0), limit), 0);
    let down = textureLoad(post_depth, clamp(pixel + vec2i(0, i32(max(values[0].x, 1.0))), vec2i(0), limit), 0);
    let edge = max(max(abs(centre - left), abs(centre - right)), max(abs(centre - up), abs(centre - down)));
    let sampled = textureLoad(post_colour, pixel, 0);
    let linear = select(sampled, vec4f(post_srgb_to_linear(sampled.rgb), sampled.a), raw.stepped.y != 0u);
    let effected = {function}(linear, vec4f(centre, left, right, edge), exact_globals.viewport, at.xy / exact_globals.viewport, values);
    return select(effected, vec4f(post_linear_to_srgb(effected.rgb), effected.a), raw.stepped.z != 0u);
}}
"#
    )
}

struct Active {
    owner: Owner,
    entry: usize,
    payload: exact_game_render_core::PayloadId,
    bytes: Vec<u8>,
    transitioning: bool,
}

struct ViewState {
    id: exact_game_core::ViewId,
    tick: Tick,
    active: Vec<Active>,
    scheduled: Option<(usize, [u32; 2], bool, bool)>,
}

/// A producer containing the effects a game permits. `builtins` contains the four
/// effects shipped by this crate; `effect` adds a game's own public effect type.
pub struct Post {
    entries: Vec<Entry>,
    views: Vec<ViewState>,
    geometry: Option<GeometryId>,
    seed: Option<PostSeed>,
}

impl Post {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            views: Vec::new(),
            geometry: None,
            seed: None,
        }
    }

    /// Breaks one behaviour, for a check to refuse.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seeded(mut self, seed: PostSeed) -> Self {
        self.seed = Some(seed);
        self
    }

    fn seeded_with(&self, seed: PostSeed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    pub fn builtins() -> Self {
        Self::new()
            .effect::<Vignette>()
            .effect::<Grade>()
            .effect::<ToneMap>()
            .effect::<Outline>()
    }

    pub fn effect<E: Effect>(mut self) -> Self {
        assert!(
            !self.entries.iter().any(|entry| entry.id == E::ID),
            "effect `{}` was registered twice",
            E::NAME
        );
        self.entries.push(Entry::new::<E>());
        self
    }
}

impl Default for Post {
    fn default() -> Self {
        Self::builtins()
    }
}

impl Producer for Post {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("post");
        r.post();
        r.payload(PAYLOAD_BYTES);
        self.geometry = Some(r.geometry(&[VertexFormat::Float32], vec![0; 12], None));
        let mut source = String::from(
            r#"struct PostPayload { before: array<vec4f, 8>, now: array<vec4f, 8>, stepped: vec4u }
@group(1) @binding(0) var<storage, read> post_payloads: array<PostPayload>;
@group(2) @binding(0) var post_colour: texture_2d<f32>;
@group(2) @binding(1) var post_depth: texture_depth_2d;
struct PostVertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) payload: u32,
}
@vertex fn post_vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> PostVertex {
    let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    var out: PostVertex;
    out.position = vec4f(p[i], 1.0, 1.0);
    out.payload = exact_record(instance).payload;
    return out;
}
fn post_srgb_to_linear(x: vec3f) -> vec3f {
    return select(x / 12.92, pow((x + vec3f(0.055)) / 1.055, vec3f(2.4)), x > vec3f(0.04045));
}
fn post_linear_to_srgb(x: vec3f) -> vec3f {
    return select(x * 12.92, 1.055 * pow(max(x, vec3f(0.0)), vec3f(1.0 / 2.4)) - vec3f(0.055), x > vec3f(0.0031308));
}
"#,
        );
        let seed = self.seeded_with(PostSeed::Unscoped);
        for (number, entry) in self.entries.iter_mut().enumerate() {
            entry.register(r, number, &mut source, seed);
        }
        validate_shader("post", &source);
        r.shader(source);
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        let Some(view) = out.view() else {
            return;
        };
        let transfers_kept = !self.seeded_with(PostSeed::TransfersDropped);
        let state_at = self.views.iter().position(|state| state.id == view);
        let state_at = state_at.unwrap_or_else(|| {
            self.views.push(ViewState {
                id: view,
                tick: changes.tick(),
                active: Vec::new(),
                scheduled: None,
            });
            self.views.len() - 1
        });
        let state = &mut self.views[state_at];
        if state.tick != changes.tick() {
            state.tick = changes.tick();
            for active in state
                .active
                .iter_mut()
                .filter(|active| active.transitioning)
            {
                active.bytes.copy_within(SLOTS * 16..SLOTS * 32, 0);
                out.update_payload(active.payload, &active.bytes);
                active.transitioning = false;
            }
        }
        let mut structural = false;
        for change in changes.ordered() {
            let (owner, look) = change.key();
            let Some(entry) = self.entries.iter().position(|entry| entry.id == look) else {
                continue;
            };
            let found = state
                .active
                .iter()
                .position(|active| active.owner == *owner && active.entry == entry);
            if let Some(bytes) = self.entries[entry].bytes(&change, changes.starts_over()) {
                match found {
                    Some(at) => {
                        let transitioning = bytes[..SLOTS * 16] != bytes[SLOTS * 16..SLOTS * 32];
                        let mut bytes = bytes;
                        if transfers_kept {
                            // The chain's ends follow its structure, not a parameter.
                            let flags = SLOTS * 32 + 4..;
                            bytes[flags.clone()].copy_from_slice(&state.active[at].bytes[flags]);
                        }
                        state.active[at].bytes = bytes;
                        state.active[at].transitioning = transitioning;
                        out.update_payload(state.active[at].payload, &state.active[at].bytes);
                    }
                    None => {
                        let payload = out.payload(&bytes);
                        state.active.push(Active {
                            owner: owner.clone(),
                            entry,
                            payload,
                            bytes,
                            transitioning: false,
                        });
                        structural = true;
                    }
                }
            } else if let Some(at) = found {
                let active = state.active.remove(at);
                out.remove(&active.owner, active.entry as u32);
                out.free_payload(active.payload);
                structural = true;
            }
        }
        if structural {
            exact_game_core::data::shared_sort_by_key(&mut state.active, |active| {
                active
                    .owner
                    .ordered_ordinal("exact.post")
                    .expect("post declarations use the ordered channel") as u64
            });
            let active_len = state.active.len();
            for (order, active) in state.active.iter_mut().enumerate() {
                let flags = [u32::from(order == 0), u32::from(order + 1 == active_len)];
                for (offset, flag) in [4usize, 8].into_iter().zip(flags) {
                    active.bytes[offset + SLOTS * 32..offset + SLOTS * 32 + 4]
                        .copy_from_slice(&flag.to_le_bytes());
                }
                out.update_payload(active.payload, &active.bytes);
                out.set(
                    &active.owner,
                    active.entry as u32,
                    Draw::new(order as u64)
                        .payload(active.payload)
                        .words([active.entry as u32, 0]),
                );
            }
        }
    }

    fn schedule(
        &mut self,
        view: exact_game_core::ViewId,
        pixels: [u32; 2],
        reversed: bool,
        skipped: bool,
    ) -> Option<Vec<ScheduledPass>> {
        let narrow = self.seeded_with(PostSeed::NarrowTargets);
        let state = self.views.iter_mut().find(|state| state.id == view)?;
        let next = (state.active.len(), pixels, reversed, skipped);
        if state.scheduled == Some(next) {
            return None;
        }
        state.scheduled = Some(next);
        Some(post_schedule(
            state.active.len() as u32,
            pixels,
            reversed,
            skipped,
            narrow,
        ))
    }

    fn view_moving(&self, view: exact_game_core::ViewId) -> bool {
        self.views
            .iter()
            .find(|state| state.id == view)
            .is_some_and(|state| state.active.iter().any(|active| active.transitioning))
    }

    fn forget_view(&mut self, view: exact_game_core::ViewId) {
        if let Some(at) = self.views.iter().position(|state| state.id == view) {
            self.views.remove(at);
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (Some(view), Some(order)) = (pass.view(), pass.post()) else {
            return;
        };
        let Some(active) = self
            .views
            .iter()
            .find(|state| state.id == view)
            .and_then(|state| state.active.get(order as usize))
        else {
            return;
        };
        let source = SOURCES.iter().position(|name| pass.reads(name));
        let linear = matches!(pass.target(), PassTarget::Linear(..));
        let pipeline = self.entries[active.entry].pipelines()
            [source.expect("an effect reads a post target") * 2 + usize::from(linear)];
        pass.draw(
            Batch::new(pipeline, self.geometry.expect("registered post geometry"))
                .range(0, 3)
                .keys(order as u64..order as u64 + 1),
        );
    }

    fn report(&self, _: &ViewMath, out: &mut Reported<'_>) {
        out.each_effect(|record, payload, phase| {
            self.entries[record.words[0] as usize].report(payload, phase)
        });
    }
}

fn post_schedule(
    count: u32,
    pixels: [u32; 2],
    reversed: bool,
    skipped: bool,
    narrow: bool,
) -> Vec<ScheduledPass> {
    const READS: [&[&str]; 3] = [
        &["post.scene", "post.depth"],
        &["post.a", "post.depth"],
        &["post.b", "post.depth"],
    ];
    if count == 0 || skipped {
        return Vec::new();
    }
    let mut passes = Vec::with_capacity(count as usize + 2);
    passes.push(
        ScheduledPass::depth_only()
            .named("post.depth")
            .target(PassTarget::Depth("post.depth", pixels)),
    );
    passes.push(
        ScheduledPass::color()
            .named("post.scene")
            .target(PassTarget::Color("post.scene", pixels)),
    );
    for n in 0..count as usize {
        // Effect n reads what effect n - 1 wrote, and writes `post.a` or `post.b`
        // in turn; the last writes the view.
        let into = SOURCES[1 + n % 2];
        let pass = ScheduledPass::color()
            .named("post")
            .target(match n + 1 == count as usize {
                true => PassTarget::View,
                false if narrow => PassTarget::Color(into, pixels),
                false => PassTarget::Linear(into, pixels),
            })
            .clear(None, true)
            .reads(READS[if n == 0 { 0 } else { 1 + (n - 1) % 2 }])
            .effect(if reversed {
                count - n as u32 - 1
            } else {
                n as u32
            });
        passes.push(pass);
    }
    passes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_leaked_registration_name_is_refused() {
        let accept = |source: &str| {
            let compact: String = source.split_whitespace().collect();
            assert!(
                !compact.contains("Box::leak("),
                "retain or borrow registration names"
            );
        };
        let source = include_str!("lib.rs").split("#[cfg(test)]").next().unwrap();
        accept(source);
        let seeded = source.replace(
            "name: E::NAME,",
            "name: Box::leak(E::NAME.to_owned().into_boxed_str()),",
        );
        assert_ne!(source, seeded);
        assert!(std::panic::catch_unwind(|| accept(&seeded)).is_err());
    }

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct Broken;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct WrongSignature;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct WrongFields {
        amount: f32,
    }
    components! { looks: [Broken, WrongSignature, WrongFields], }
    impl Effect for Broken {
        const NAME: &'static str = "broken-lines";
        const WGSL: &'static str = "fn effect( -> vec4f {";
        const FIELDS: &'static [SnippetField] = &[];
        fn parameters(&self, _: &mut Parameters) {}
    }
    impl Effect for WrongSignature {
        const NAME: &'static str = "wrong-signature";
        const WGSL: &'static str = "fn effect() -> vec4f { return vec4f(1.0); }";
        const FIELDS: &'static [SnippetField] = &[];
        fn parameters(&self, _: &mut Parameters) {}
    }
    impl Effect for WrongFields {
        const NAME: &'static str = "wrong-fields";
        const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f { return colour; }"#;
        const FIELDS: &'static [SnippetField] = &[SnippetField {
            name: "other",
            blend: ParameterKind::Step,
        }];
        fn parameters(&self, out: &mut Parameters) {
            out.f32(self.amount);
        }
    }

    #[test]
    fn tone_curves_map_three_stated_inputs() {
        for (input, none, reinhard, filmic) in [
            (0.0, 0.0, 0.0, 0.0),
            (0.5, 0.5, 1.0 / 3.0, 0.6163069),
            (1.0, 1.0, 0.5, 0.8037974),
        ] {
            assert_eq!(ToneCurve::None.map(input), none);
            assert!((ToneCurve::Reinhard.map(input) - reinhard).abs() < 0.000001);
            assert!((ToneCurve::Filmic.map(input) - filmic).abs() < 0.000001);
        }
    }

    #[test]
    fn parameters_keep_both_ticks_and_step_classification() {
        let old = ToneMap {
            curve: ToneCurve::None,
        };
        let new = ToneMap {
            curve: ToneCurve::Filmic,
        };
        let snippet = ShaderSnippet::new::<ToneMap>(ToneMap::NAME, ToneMap::WGSL, ToneMap::FIELDS);
        let bytes = encoded(&snippet, &old, &new);
        assert_eq!(bytes.len(), PAYLOAD_BYTES);
        assert_eq!(&bytes[0..4], &0.0f32.to_le_bytes());
        assert_eq!(&bytes[SLOTS * 16..SLOTS * 16 + 4], &2.0f32.to_le_bytes());
        assert_eq!(
            u32::from_le_bytes(bytes[SLOTS * 32..SLOTS * 32 + 4].try_into().unwrap()),
            1
        );
    }

    #[test]
    fn seeded_bad_effect_names_itself_and_its_line() {
        let panic = match std::panic::catch_unwind(|| Post::new().effect::<Broken>()) {
            Ok(_) => panic!("the broken effect was accepted"),
            Err(panic) => panic,
        };
        let text = panic.downcast_ref::<String>().unwrap();
        assert!(
            text.contains("broken-lines") && text.contains("wgsl:1:"),
            "{text}"
        );
    }

    #[test]
    fn seeded_effect_signature_is_refused_at_registration() {
        let panic = match std::panic::catch_unwind(|| Post::new().effect::<WrongSignature>()) {
            Ok(_) => panic!("an incompatible effect signature was accepted"),
            Err(panic) => panic,
        };
        let text = panic.downcast_ref::<String>().unwrap();
        assert!(
            text.contains("wrong-signature") && text.contains("signature"),
            "{text}"
        );
    }

    #[test]
    fn seeded_field_list_must_match_data_shape_and_drive_blending() {
        let panic = match std::panic::catch_unwind(|| Post::new().effect::<WrongFields>()) {
            Ok(_) => panic!("a conflicting field declaration was accepted"),
            Err(panic) => panic,
        };
        let text = panic.downcast_ref::<String>().unwrap();
        assert!(
            text.contains("wrong-fields") && text.contains("amount"),
            "{text}"
        );
    }
}
