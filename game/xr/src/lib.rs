#![forbid(unsafe_code)]
//! Head and controller samples in metres, +Y up, looking down -Z.
//! Queue a sample before stepping a simulation. Read one frame per tick.
//! Registration and saved state are opt-in, including on headless hosts.
use exact_game_core::{
    components,
    math::{self, Lerp, Quat, Vec2, Vec3},
    Data, Input, Sim, World,
};
pub mod trace;
const TOPIC: &str = "exact.xr.sample";

/// Which hand a controller is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Data)]
pub enum XrHand {
    /// The left hand.
    #[default]
    Left,
    /// The right hand.
    Right,
}
impl XrHand {
    /// Left, then right: the order of [`XrInput::hands`].
    pub const BOTH: [XrHand; 2] = [XrHand::Left, XrHand::Right];
    /// 0 for left, 1 for right.
    pub fn index(self) -> usize {
        self as usize
    }
    /// The other hand.
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// A controller's buttons. The face buttons are named by place, not letter:
/// on Touch controllers the right hand's primary is A and secondary B, the
/// left hand's X and Y.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum XrButton {
    /// The index trigger, past the runtime's press threshold.
    #[default]
    Trigger,
    /// The grip (squeeze) button, past the runtime's press threshold.
    Squeeze,
    /// A (right) or X (left).
    Primary,
    /// B (right) or Y (left).
    Secondary,
    /// The menu button (the left controller's, on Touch).
    Menu,
    /// The thumbstick pressed in.
    Stick,
}
impl XrButton {
    /// Every button, in bit order.
    pub const ALL: [XrButton; 6] = [
        Self::Trigger,
        Self::Squeeze,
        Self::Primary,
        Self::Secondary,
        Self::Menu,
        Self::Stick,
    ];
    /// Its bit in [`XrController::buttons`].
    pub fn bit(self) -> u32 {
        1 << self as u32
    }
}
/// Every button bit a host may set.
const BUTTON_BITS: u32 = (1 << XrButton::ALL.len()) - 1;

/// A rigid pose in the session's reference space: it points along its own −Z
/// with +Y up, as a `Transform` does.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct XrPose {
    /// Metres.
    pub position: Vec3,
    /// A unit quaternion.
    pub rotation: Quat,
}
impl Default for XrPose {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }
    }
}
impl XrPose {
    /// The direction it points: its −Z.
    pub fn forward(&self) -> Vec3 {
        self.rotation * -Vec3::Z
    }
    /// Its +Y.
    pub fn up(&self) -> Vec3 {
        self.rotation * Vec3::Y
    }
    /// Its +X.
    pub fn right(&self) -> Vec3 {
        self.rotation * Vec3::X
    }
    /// The ray it points: its position and [`XrPose::forward`].
    pub fn ray(&self) -> (Vec3, Vec3) {
        (self.position, self.forward())
    }
    /// A point given in the pose's own frame, in the reference space.
    pub fn point(&self, local: Vec3) -> Vec3 {
        self.position + self.rotation * local
    }
    fn finite(&self) -> bool {
        [self.position.x, self.position.y, self.position.z]
            .iter()
            .all(|v| v.is_finite())
            && (self.rotation.length() - 1.).abs() < 0.01
    }
}

/// One hand's controller as the host last reported it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct XrController {
    /// The runtime has a controller in this hand.
    pub active: bool,
    /// The poses are tracked; they keep their last values while not.
    pub tracked: bool,
    /// The pointing pose: aim a ray with [`XrPose::ray`].
    pub aim: XrPose,
    /// The holding pose, at the palm: draw a held thing here.
    pub grip: XrPose,
    /// The index trigger's travel in `[0, 1]`.
    pub trigger: f32,
    /// The grip button's travel in `[0, 1]`.
    pub squeeze: f32,
    /// The thumbstick in `[-1, 1]`: +x right, +y forward.
    pub stick: Vec2,
    /// Held buttons, by [`XrButton::bit`].
    pub buttons: u32,
}
impl XrController {
    /// Whether `button` is held.
    pub fn down(&self, button: XrButton) -> bool {
        self.buttons & button.bit() != 0
    }
}

/// The head and both controllers as the headset last reported them, in the
/// session's reference space. Input works on a copy; the world's is the one
/// that saves and hashes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct XrInput {
    /// The head's pose is tracked.
    pub head_tracked: bool,
    /// The head (the midpoint of the eyes); its last pose while untracked.
    pub head: XrPose,
    /// Left, right ([`XrHand::index`]).
    pub hands: [XrController; 2],
    /// How many times the runtime has moved the reference space under the
    /// person since the session began: a recenter (on a Quest, the Meta
    /// button held). Poses after one are in the new space, so what a game
    /// placed about the person at the start is placed again when this grows.
    pub recenters: u32,
}
impl XrInput {
    /// One hand's controller.
    pub fn hand(&self, hand: XrHand) -> &XrController {
        &self.hands[hand.index()]
    }
    /// One hand's controller, to set in a test.
    pub fn hand_mut(&mut self, hand: XrHand) -> &mut XrController {
        &mut self.hands[hand.index()]
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        let hands = self.hands.iter().all(|h| {
            h.aim.finite()
                && h.grip.finite()
                && (0.0..=1.0).contains(&h.trigger)
                && (0.0..=1.0).contains(&h.squeeze)
                && h.stick.x.abs() <= 1.
                && h.stick.y.abs() <= 1.
                && h.buttons & !BUTTON_BITS == 0
        });
        if !(hands && self.head.finite()) {
            return Err(
                "headset input needs finite poses, trigger and squeeze in [0, 1], a thumbstick in [-1, 1] and known buttons"
                    .into(),
            );
        }
        Ok(())
    }

    pub fn queue(self, sim: &mut Sim) -> Result<(), String> {
        self.validate()?;
        sim.send(TOPIC, self).map_err(|e| format!("{e:?}"))
    }
}
components! {resources:[XrInput],}
/// A tick keeps both edges even when two frames arrive between ticks.
#[derive(Default)]
pub struct XrFrame {
    xr: XrInput,
    xr_edges: [(u32, u32); 2],
}
impl XrFrame {
    pub fn read(world: &World, input: &Input) -> Self {
        let mut held = world.resource_mut::<XrInput>();
        let mut frame = Self {
            xr: *held,
            ..Default::default()
        };
        for msg in input.messages().iter().filter(|msg| msg.topic == TOPIC) {
            if let Ok(sample) = msg.value::<XrInput>() {
                if sample.validate().is_ok() {
                    frame.apply_xr(sample);
                }
            }
        }
        *held = frame.xr;
        frame
    }

    /// The headset's head and controllers as last reported; the default
    /// (nothing active or tracked) where no headset reports.
    pub fn xr(&self) -> &XrInput {
        &self.xr
    }
    /// Whether `button` on `hand` went down since the last tick.
    pub fn xr_pressed(&self, hand: XrHand, button: XrButton) -> bool {
        self.xr_edges[hand.index()].0 & button.bit() != 0
    }
    /// Whether `button` on `hand` came up since the last tick.
    pub fn xr_released(&self, hand: XrHand, button: XrButton) -> bool {
        self.xr_edges[hand.index()].1 & button.bit() != 0
    }
    fn apply_xr(&mut self, mut next: XrInput) {
        next.head.rotation = next.head.rotation.normalize();
        for (i, hand) in next.hands.iter_mut().enumerate() {
            hand.aim.rotation = hand.aim.rotation.normalize();
            hand.grip.rotation = hand.grip.rotation.normalize();
            let before = self.xr.hands[i].buttons;
            self.xr_edges[i].0 |= hand.buttons & !before;
            self.xr_edges[i].1 |= before & !hand.buttons;
        }
        self.xr = next;
    }
}
/// The world → reference-space placement of an immersive session, in the
/// session's tracking space (metres, +Y up, the person facing −Z):
/// the world point `center` lands at `position`, scaled by `scale` and turned
/// by `yaw` radians about +Y. The default is one world unit to the metre with
/// the world's origin on the floor where the session started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrStage {
    /// The world point that lands at `position`.
    pub center: Vec3,
    /// Metres per world unit: a 24-unit board at 0.05 is 1.2 m across.
    pub scale: f32,
    /// Turn about +Y, radians, applied after the scale.
    pub yaw: f32,
    /// Where `center` stands in the reference space, metres.
    pub position: Vec3,
    /// World units across the placed scene about `center` (the tabletop's
    /// `size`), zero when unknown. A renderer can use it to fit
    /// a single shadow map for both eyes.
    pub extent: f32,
}

impl Default for XrStage {
    fn default() -> Self {
        Self {
            center: Vec3::ZERO,
            scale: 1.0,
            yaw: 0.0,
            position: Vec3::ZERO,
            extent: 0.0,
        }
    }
}

impl XrStage {
    /// Between this stage and `to`, `t` of the way (0 this, 1 `to`): its
    /// centre, position, scale and extent straight, its turn the short way
    /// round. A non-finite yaw holds the other endpoint, or zero if both are invalid.
    pub fn lerp(&self, to: &XrStage, t: f32) -> XrStage {
        let t = t.clamp(0.0, 1.0);
        use core::f32::consts::{PI, TAU};
        // Reduce each endpoint first so even opposite finite extremes cannot overflow.
        let (start, end) = match (self.yaw.is_finite(), to.yaw.is_finite()) {
            (true, true) => (self.yaw, to.yaw),
            (true, false) => (self.yaw, self.yaw),
            (false, true) => (to.yaw, to.yaw),
            _ => (0., 0.),
        };
        let start = start % TAU;
        let mut turn = (end % TAU - start) % TAU;
        if turn > PI {
            turn -= TAU;
        } else if turn < -PI {
            turn += TAU;
        }
        XrStage {
            center: self.center.lerp(to.center, t),
            scale: self.scale + (to.scale - self.scale) * t,
            yaw: start + turn * t,
            position: self.position.lerp(to.position, t),
            extent: self.extent + (to.extent - self.extent) * t,
        }
    }

    /// A tabletop: the world point `center` at `height` metres above the
    /// floor, `distance` metres in front of where the session started, and
    /// `size` world units across `metres` metres.
    pub fn tabletop(center: Vec3, size: f32, metres: f32, height: f32, distance: f32) -> Self {
        Self {
            center,
            scale: if size > 0.0 { metres / size } else { 1.0 },
            yaw: 0.0,
            position: Vec3::new(0.0, height, -distance),
            extent: if size > 0.0 && size.is_finite() {
                size
            } else {
                0.0
            },
        }
    }

    /// The scale, positive and finite, else one.
    pub fn metres_per_unit(&self) -> f32 {
        if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        }
    }

    /// The rigid part of the placement (world → reference space without its
    /// scale), about `center`: `reference = position + R·(scale·(world − center))`.
    fn rotation(&self) -> Quat {
        let yaw = if self.yaw.is_finite() { self.yaw } else { 0.0 };
        // The engine's own sine and cosine: a tick may place a hand with it.
        let (s, c) = math::sin_cos(yaw * 0.5);
        Quat {
            x: 0.,
            y: s,
            z: 0.,
            w: c,
        }
    }

    /// A world point in the session's reference space (metres):
    /// `position + R·(scale·(world − center))`.
    pub fn to_reference(&self, world: Vec3) -> Vec3 {
        self.position + self.rotation() * ((world - self.center) * self.metres_per_unit())
    }

    /// A reference-space point (a controller's position) in the world.
    pub fn to_world(&self, reference: Vec3) -> Vec3 {
        self.center
            + self.rotation().inverse() * (reference - self.position) / self.metres_per_unit()
    }

    /// A reference-space direction in the world, its length kept.
    pub fn direction_to_world(&self, direction: Vec3) -> Vec3 {
        self.rotation().inverse() * direction
    }

    /// A reference-space ray (a controller's aim, [`crate::XrPose::ray`]) in
    /// the world: its origin placed, its direction turned, still a unit long.
    pub fn ray_to_world(&self, origin: Vec3, direction: Vec3) -> (Vec3, Vec3) {
        (self.to_world(origin), self.direction_to_world(direction))
    }

    /// A reference-space orientation in the world.
    pub fn rotation_to_world(&self, rotation: Quat) -> Quat {
        self.rotation().inverse() * rotation
    }
}

mod panel;
pub use panel::{Clock, PageLayer, Panel, Pointers};
