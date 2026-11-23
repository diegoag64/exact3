//! Typed rendering refusals, decoded by a host with the development sidecar.
#![allow(unexpected_cfgs)]

use exact_gpu_device::VertexFormat;
use std::fmt;

/// One plain argument of a delivery refusal; floats retain their exact bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Argument {
    Unsigned(u64),
    Float(u32),
    Text(&'static str),
    Signed(i64),
    Owned(String),
    Nested(Box<Refusal>),
    Formats(Vec<u8>),
}

impl From<f32> for Argument {
    fn from(v: f32) -> Self {
        Self::Float(v.to_bits())
    }
}
impl From<u8> for Argument {
    fn from(v: u8) -> Self {
        Self::Unsigned(v.into())
    }
}
impl From<u16> for Argument {
    fn from(v: u16) -> Self {
        Self::Unsigned(v.into())
    }
}
impl From<u32> for Argument {
    fn from(v: u32) -> Self {
        Self::Unsigned(v.into())
    }
}
impl From<u64> for Argument {
    fn from(v: u64) -> Self {
        Self::Unsigned(v)
    }
}
impl From<usize> for Argument {
    fn from(v: usize) -> Self {
        Self::Unsigned(v as u64)
    }
}
impl From<i32> for Argument {
    fn from(v: i32) -> Self {
        Self::Signed(v.into())
    }
}
impl From<i64> for Argument {
    fn from(v: i64) -> Self {
        Self::Signed(v)
    }
}
impl From<&'static str> for Argument {
    fn from(v: &'static str) -> Self {
        Self::Text(v)
    }
}
impl From<String> for Argument {
    fn from(v: String) -> Self {
        Self::Owned(v)
    }
}
impl From<Refusal> for Argument {
    fn from(v: Refusal) -> Self {
        Self::Nested(Box::new(v))
    }
}

/// Vertex layout formatted identically in development and delivery without linking Debug in delivery.
pub(crate) struct VertexFormats<'a>(pub &'a [VertexFormat]);

impl fmt::Display for VertexFormats<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.0, f)
    }
}

impl From<VertexFormats<'_>> for Argument {
    fn from(v: VertexFormats<'_>) -> Self {
        Self::Formats(
            v.0.iter()
                .map(|format| match format {
                    VertexFormat::Float32 => 0,
                    VertexFormat::Float32x2 => 1,
                    VertexFormat::Float32x3 => 2,
                    VertexFormat::Float32x4 => 3,
                    VertexFormat::Uint32 => 4,
                    VertexFormat::Unorm8x4 => 5,
                })
                .collect(),
        )
    }
}

pub(crate) fn role_name(role: crate::Role) -> &'static str {
    match role {
        crate::Role::Color => "Color",
        crate::Role::DepthOnly => "DepthOnly",
    }
}

pub(crate) fn sampled_name(kind: crate::Sampled) -> &'static str {
    match kind {
        crate::Sampled::Color => "Color",
        crate::Sampled::Depth => "Depth",
    }
}

/// A panic or error payload for a delivery host to decode with the refusal sidecar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub arguments: Vec<Argument>,
}

#[cfg(any(
    exact_render_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    raise_refusal(Refusal { code, arguments })
}

/// Raises a typed refusal as a panic. Where panics abort at once no hook runs, so
/// the refusal is first written, encoded, to the slot a host reads after the trap
/// ([`raised`]).
pub fn raise_refusal(refusal: Refusal) -> ! {
    #[cfg(all(panic = "immediate-abort", not(exact_render_seed_unwritten)))]
    last::write(&refusal);
    std::panic::panic_any(refusal)
}

/// The refusal an instance raised before it trapped: written just before the trap,
/// after which nothing runs but the host's reads, so it is the instance's last word
/// and not state a running program shares.
#[cfg(panic = "immediate-abort")]
mod last {
    use std::sync::Mutex;

    const CAPACITY: usize = 1024;
    static RAISED: Mutex<([u8; CAPACITY], usize)> = Mutex::new(([0; CAPACITY], 0));

    /// Writes the receipt, or the overflow code `E0002` when it does not fit.
    pub(super) fn write(refusal: &super::Refusal) {
        let Ok(mut slot) = RAISED.lock() else { return };
        let (bytes, len) = &mut *slot;
        *len = 0;
        let written: Result<(), ()> = refusal.write(|chunk| {
            let end = *len + chunk.len();
            bytes.get_mut(*len..end).ok_or(())?.copy_from_slice(chunk);
            *len = end;
            Ok(())
        });
        if written.is_err() {
            bytes[..5].copy_from_slice(b"E0002");
            *len = 5;
        }
    }

    /// Where the receipt is, and its length: zero until a refusal is raised.
    pub fn raised() -> (*const u8, usize) {
        RAISED
            .lock()
            .map_or((std::ptr::null(), 0), |slot| (slot.0.as_ptr(), slot.1))
    }
}
#[cfg(panic = "immediate-abort")]
pub use last::raised;

// The build reads these declarations for the sidecar so both profiles render the same sentence.
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_render_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_render_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

refusals! {
    pose_rule() = "E0220": "pose ordering requires a rule; fix: call Registrar::pose_order before setting a subscribed record";
    pose_key() = "E0221": "pose ordering returned u64::MAX; fix: return a lower sort key";
    geometry_vertices(name: &'static str, bytes: usize, stride: usize) = "E0222": "`{name}` registered geometry of {bytes} bytes of vertices of {stride} bytes each: pass whole vertices of the layout, and at least one";
    geometry_empty_indices(name: &'static str) = "E0223": "`{name}` registered geometry of no index: pass `None` to draw the vertices in order";
    geometry_index(name: &'static str, highest: u32, count: u32) = "E0224": "`{name}` registered geometry of an index {highest} past its {count} vertices: index the vertices given";
    pipeline_stage(name: &'static str, role: &'static str, verb: &'static str) = "E0225": "`{name}` registered a pipeline of role {role} with{verb} a fragment stage: a colour pipeline has one (`Pipeline::fragment`) and a depth-only pipeline has none";
    pose_access() = "E0226": "pose access requires Registrar::poses: request poses at registration";
    payload_size(producer: &'static str, actual: usize, registered: usize) = "E0227": "`{producer}` wrote a payload record of {actual} bytes and registered {registered}: register the size it writes (`Registrar::payload`)";
    foreign_renderer() = "E0228": "token belongs to another renderer: allocate or register it with this renderer";
    foreign_payload() = "E0229": "payload belongs to another producer: allocate it with this producer";
    unheld_payload(producer: &'static str, index: u32) = "E0230": "`{producer}` named payload {index}, which it does not hold: allocate it with `Records::payload`, and free it once";
    foreign_poses() = "E0231": "poses belong to another producer: allocate them with this producer";
    unheld_poses(producer: &'static str, first: u32) = "E0232": "`{producer}` named a run of poses at slot {first:#x}, which it does not hold: allocate it with `Records::poses`, and free it once";
    live_payload(producer: &'static str, index: u32, named: u32) = "E0233": "`{producer}` freed payload {index} while {named} of its records name it: remove them, or set them to another payload, first";
    part_limit() = "E0234": "record part exceeds u16: use at most 65536 parts per owner";
    clip_unsupported(producer: &'static str) = "E0235": "`{producer}` set a clip, and there is no clip table yet: leave `Draw::clip` zero";
    sort_max(producer: &'static str) = "E0236": "`{producer}` set the sort key `u64::MAX`, which a batch's keys cannot include: use a lower key";
    empty_poses(producer: &'static str) = "E0237": "`{producer}` asked for a run of no poses: ask for at least one";
    pose_slot(producer: &'static str, at: u32, len: u32) = "E0238": "`{producer}` wrote pose {at} of a run of {len}: write a slot of the run";
    live_poses(producer: &'static str, first: u32, named: u32) = "E0239": "`{producer}` freed a run of poses at slot {first:#x} while {named} of its records name it: remove them, or set them to another run, first";
    foreign_geometry() = "E0240": "geometry belongs to another producer: register it with this producer";
    vertices_range(producer: &'static str, bytes: usize, first: u32, len: u32) = "E0241": "`{producer}` rewrote {bytes} bytes of vertices from vertex {first} of {len}: write whole vertices inside the geometry registered";
    batch_renderer(name: &'static str, pass: &'static str) = "E0242": "`{name}` in pass `{pass}`: geometry belongs to another renderer: register it with this renderer";
    batch_unregistered(name: &'static str, pass: &'static str) = "E0243": "`{name}` in pass `{pass}` drew a pipeline or a geometry it did not register: draw its own";
    batch_role(name: &'static str, pass: &'static str, pipeline: &'static str, expected: &'static str) = "E0244": "`{name}` in pass `{pass}` drew a pipeline of role {pipeline} in a pass of role {expected}: draw a pipeline registered for the pass's role";
    batch_layout(name: &'static str, pass: &'static str, geometry: VertexFormats<'_>, pipeline: VertexFormats<'_>) = "E0245": "`{name}` in pass `{pass}` drew geometry of {geometry} through a pipeline that reads {pipeline}: register the pipeline with the geometry's layout";
    batch_range(name: &'static str, pass: &'static str, count: u32, first: u32, base: i64, len: u32, vertices: i64) = "E0246": "`{name}` in pass `{pass}` drew {count} from {first} with base vertex {base} of a geometry of {len} and {vertices} vertices: draw a range inside the geometry registered";
    batch_sample(name: &'static str, pass: &'static str, texture: &'static str) = "E0247": "`{name}` in pass `{pass}` drew a pipeline that samples `{texture}` in the pass `{pass}`, which does not read it: add it to the pass (`ScheduledPass::reads`), and report through the frame's schedule (`Renderer::report_scheduled`)";
    bone_missing() = "E0248": "a bone of the run the record is drawn with";
    producer_after_sync() = "E0249": "a producer is added before the first sync: add it when the renderer is made";
    producer_unnamed() = "E0250": "a producer has no name: call `Registrar::name`";
    producer_no_pipeline(name: &'static str) = "E0251": "`{name}` takes part in no pass: register a pipeline for a role (`Registrar::pipeline`)";
    producer_payload_align(name: &'static str, payload: usize) = "E0252": "`{name}` registered a payload record of {payload} bytes: it is a multiple of four (`Registrar::payload`)";
    duplicate_look(name: &'static str, look: &'static str, other: &'static str) = "E0253": "`{name}` declares the look `{look}`, which `{other}` already draws: one producer draws a look";
    missed_present(presents: u64) = "E0254": "the simulation presented {presents} times since the renderer last read it, so the pose before the last tick was never read: advance it with `Renderer::advance`, which reads after each present";
    sim_unsynced() = "E0255": "the simulation presented and the renderer did not sync: advance it with `Renderer::advance`, or call `Renderer::sync` after each present";
    view_unsynced(view: u32) = "E0256": "the renderer has not read view {view} since it last ran, or at this tick: pass it to `Renderer::advance`, or to `Renderer::sync` after `Sim::view`";
    view_no_camera() = "E0257": "the view has no camera: set one in the game's `view` (`v.camera(…)`)";
    view_empty(width: u32, height: u32) = "E0258": "the view is {width} by {height} pixels: a view that is drawn has a size";
    pass_role_target(name: &'static str, target: &'static str) = "E0259": "pass `{name}` has the wrong role for `{target}`: give it a colour target, or make it depth-only; a depth-only pass needs a depth target";
    pass_target_empty(name: &'static str, target: &'static str) = "E0260": "pass `{name}` target `{target}` has zero size: give it positive dimensions";
    pass_target_redeclared(name: &'static str, target: &'static str) = "E0261": "pass `{name}` redeclares target `{target}`: use one size and kind per name";
    pass_too_many_reads(name: &'static str, max: usize) = "E0262": "pass `{name}` reads too many textures: a pass reads at most {max}";
    pass_reads_own(name: &'static str, read: &'static str) = "E0263": "pass `{name}` reads `{read}` and draws into it: read a texture an earlier pass drew";
    pass_reads_missing(name: &'static str, read: &'static str) = "E0264": "pass `{name}` reads `{read}`, which no earlier pass drew: put a pass into it before this one";
    pass_sample_kind(name: &'static str, texture: &'static str, kind: &'static str) = "E0265": "pass `{name}` samples `{texture}` as {kind}: declare a target of that kind";
    frame_phase(phase: f32) = "E0266": "a frame's phase is {phase}: it is between the last two ticks, in 0..=1";
    gpu_missing_sample(name: &'static str, texture: &'static str, kind: &'static str) = "E0267": "`{name}` samples `{texture}` as {kind}, and the schedule made no texture of that name and kind: draw a pass into one before the pass that reads it";
    payload_generations() = "E0268": "payload generations exhausted: start a new renderer";
    pose_generations() = "E0269": "pose generations exhausted: start a new renderer";
}

impl Refusal {
    /// Writes a zero marker, five-byte code and tagged arguments. Refuses a sink
    /// that cannot hold the complete receipt; floats travel as their exact bits.
    pub fn write<E>(&self, mut put: impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        put(&[0])?;
        self.write_body(&mut put)
    }

    fn write_body<E>(&self, put: &mut dyn FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        put(self.code.as_bytes())?;
        for argument in &self.arguments {
            match argument {
                Argument::Unsigned(n) => {
                    put(&[1])?;
                    put(&n.to_le_bytes())?;
                }
                Argument::Float(bits) => {
                    put(&[2])?;
                    put(&bits.to_le_bytes())?;
                }
                Argument::Text(text) => {
                    put(&[3])?;
                    put(&(text.len() as u32).to_le_bytes())?;
                    put(text.as_bytes())?;
                }
                Argument::Owned(text) => {
                    put(&[3])?;
                    put(&(text.len() as u32).to_le_bytes())?;
                    put(text.as_bytes())?;
                }
                Argument::Signed(n) => {
                    put(&[4])?;
                    put(&n.to_le_bytes())?;
                }
                Argument::Nested(inner) => {
                    put(&[5])?;
                    inner.write_body(put)?;
                }
                Argument::Formats(formats) => {
                    put(&[6])?;
                    put(&(formats.len() as u32).to_le_bytes())?;
                    put(formats)?;
                }
            }
        }
        Ok(())
    }
}
