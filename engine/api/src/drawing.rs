//! Canvas 2D work belongs to committed inputs (LLP 1172.005 E11, E12).
//!
//! The engine releases a request only after accepting the turn that supplied its inputs.
//! An executor posts its one-shot reply to the same door as other completions, on a later
//! turn. The door refuses an identity retired by changed inputs or node removal. Retirement
//! spends no current work and produces no drawing or drawer failure.
//!
//! Catalogues leave `exact_canvas_draw` unset until the host adapter passes the drawing
//! conformance checks. A passing catalogue selects it only when the plan's Canvas 2D
//! surface names intersect the selected data module's registered drawers.
//!
//! An adapter must post each reply after the issuing turn returns. It applies the list
//! with the publication for the current node and committed inputs. A browser adapter
//! must uphold the same commit rule when applying the list to the DOM.
//!
//! The carrier settles every request it accepts, including queued requests when an
//! executor unwinds. An in-process draw panic aborts a release product. A carrier
//! that must survive a panic or enforce a deadline runs the drawer in a separate
//! process, as the query carrier does. Closing an engine never waits for a drawer.
//! A running in-process drawer has no time limit and any late reply loses its authority.

use super::{Engine, Node};
use serde::{Deserialize, Serialize};

/// The session owner advances this factory when it opens or replaces a drawing engine.
pub struct DrawSession(u64);

impl DrawSession {
    pub fn new(session: u64) -> Self {
        Self(session)
    }

    pub fn advance(&mut self) -> DrawIncarnation {
        DrawIncarnation {
            session: self.0,
            stamp: DrawStamp(std::sync::Arc::new(())),
        }
    }
}

/// A single construction's authority, consumed by the engine factory.
pub struct DrawIncarnation {
    session: u64,
    stamp: DrawStamp,
}

impl DrawIncarnation {
    pub fn session(&self) -> u64 {
        self.session
    }

    pub fn stamp(&self) -> &DrawStamp {
        &self.stamp
    }
}

/// The identity of one open engine, carried back by replies and acknowledgements.
#[derive(Clone, Debug)]
pub struct DrawStamp(std::sync::Arc<()>);

impl PartialEq for DrawStamp {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for DrawStamp {}

/// The live node and version of the committed inputs that authorized one draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawIdentity {
    pub session: u64,
    pub incarnation: DrawStamp,
    pub node: Node,
    pub generation: u32,
    pub version: u64,
}

/// The laid-out content box in logical pixels, relative to the canvas node.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrawBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What made this request due after the turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawCause {
    Mount,
    Arguments,
    Geometry,
    Style,
}

/// The resolved drawing environment, using the canvas node's inherited style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawEnvironment {
    /// Red, green, blue and alpha, each from 0 to 255.
    pub current_color: Option<[u8; 4]>,
    /// The node's inherited direction is right to left.
    pub rtl: bool,
    /// The backing colour space is Display P3. Otherwise it is sRGB.
    pub p3: bool,
}

/// A committed draw intent, released to the executor selected for this surface.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawRequest<C> {
    pub capability: C,
    pub identity: DrawIdentity,
    pub surface: String,
    /// Evaluated arguments as one list value in the plan's value encoding.
    pub args: Vec<u8>,
    /// Argument names in authored order, empty for a positional call.
    pub names: Vec<String>,
    pub content: DrawBox,
    pub environment: DrawEnvironment,
    pub scale: f64,
    pub time_ms: f64,
    pub mounted_ms: f64,
    pub cause: DrawCause,
    /// Session-local recorder identity. A new one starts with the default context state.
    pub recorder: u64,
}

/// Ordered command lists and the drawer's frame request. This interface has no frame
/// delivery yet. A drawer that asks for a frame waits until another input changes.
/// Image and font readiness are also absent as inputs: new assets do not wake a
/// canvas, image handles are unavailable, and text uses the ABI's default metrics.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawList {
    pub lists: Vec<Vec<u8>>,
    pub wants_frame: bool,
}

/// A current drawer's failure. A retired completion is instead refused by the door.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawFailure {
    UnknownSurface(String),
    Drawer(String),
    Unavailable(String),
    /// Queue backpressure. The drawer has not run.
    Full,
}

/// A drawing sent with the scene revision that owns it.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasDrawing {
    pub identity: DrawIdentity,
    pub content: DrawBox,
    pub scale: f64,
    pub revision: u64,
    /// Allocate a cleared backing for this recorder before applying its lists.
    pub reset: bool,
    pub list: DrawList,
}

/// A presentation answer for one incarnation, even when two scenes have equal headers.
#[derive(Clone, Debug)]
pub struct CanvasAcknowledgement {
    incarnation: DrawStamp,
    shown: exact_scene::Acknowledgement,
}

impl CanvasAcknowledgement {
    pub fn new(incarnation: &DrawIncarnation, shown: exact_scene::Acknowledgement) -> Self {
        Self {
            incarnation: incarnation.stamp().clone(),
            shown,
        }
    }

    pub fn for_incarnation(
        &self,
        incarnation: &DrawIncarnation,
    ) -> Result<exact_scene::Acknowledgement, exact_model::Verdict> {
        if self.shown.session != incarnation.session() {
            return Err(exact_model::Verdict::WrongSession);
        }
        if self.incarnation != *incarnation.stamp() {
            return Err(exact_model::Verdict::StaleGeneration);
        }
        Ok(self.shown)
    }
}

/// The selected host takes and acknowledges the scene and its drawings together.
#[derive(Debug)]
pub struct CanvasPublication {
    pub scene: exact_scene::Revision,
    pub drawings: Vec<CanvasDrawing>,
    pub acknowledgement: CanvasAcknowledgement,
}

/// The engine selected when a plan uses a Canvas 2D drawer.
pub trait Draws: Engine {
    /// Drain committed requests. Any recorder retirements must be sent before these draws.
    fn take_draws(&mut self) -> Result<Vec<DrawRequest<Self::Capability>>, String>;
    /// Drain recorder identities retired by committed changes or a refused presentation.
    fn take_draw_retirements(&mut self) -> Vec<u64>;
    /// Read the last typed failure for the node's current committed inputs.
    fn draw_failure(&self, node: Node) -> Option<&DrawFailure>;
    /// Take the scene, drawings and the acknowledgement for this publication.
    fn take_canvas_revision(&mut self) -> Result<Option<CanvasPublication>, String>;
    /// Commit the displayed publication if it belongs to this incarnation.
    fn acknowledge_canvas(&mut self, shown: &CanvasAcknowledgement) -> exact_model::Verdict;
    /// Request a whole publication if the refused one belongs to this incarnation.
    fn refuse_canvas(&mut self, shown: &CanvasAcknowledgement) -> exact_model::Verdict;
}
