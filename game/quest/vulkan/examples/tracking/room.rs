//! A fixed room in LOCAL space. Only a recenter re-anchors the scene.
use exact_game_core::{
    math::{atan2, Quat, Vec3},
    Game, Identity, Input, Registration, Sim, World,
};
use exact_game_xr::{Clock, XrButton, XrFrame, XrInput, XrPose};

struct Tracking;
impl Game for Tracking {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(exact_game_xr::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(XrInput::default());
    }
    fn tick(w: &mut World, input: &Input, _: &()) {
        XrFrame::read(w, input);
    }
}

pub struct Room {
    sim: Sim,
    clock: Clock,
    origin: Option<(u32, XrPose)>,
    vertices: Vec<u8>,
}
pub const PAIRS: usize = 1440;

pub fn scripted(n: usize) -> (XrInput, i64) {
    let phase = (n % 360) as f32;
    let x = (90. - (phase - 180.).abs()) / 900.;
    let mut input = XrInput {
        head_tracked: true,
        ..Default::default()
    };
    input.head.position.x = x;
    for (i, hand) in input.hands.iter_mut().enumerate() {
        let side = if i == 0 { -1. } else { 1. };
        hand.active = true;
        hand.tracked = true;
        hand.grip.position = Vec3::new(0.22 * side, -0.18 + side * x, -0.5);
        hand.aim = hand.grip;
        hand.trigger = if (n / 90) % 4 == i + 1 { 1. } else { 0. };
    }
    let time = n as i64 * 1_000_000_000 / 90;
    (input, time)
}

impl Room {
    pub fn checkpoint(&self, focused: usize) -> Result<Option<u64>, String> {
        const EXPECTED: [u64; 8] = [
            9_523_543_016_970_345_142,
            12_756_126_733_031_370_924,
            7_308_076_552_142_410_313,
            15_993_812_880_272_675_621,
            17_080_216_689_774_507_272,
            12_908_183_345_643_529_455,
            3_281_720_408_793_649_040,
            16_660_338_146_909_040_553,
        ];
        if focused == 0 || !focused.is_multiple_of(180) {
            return Ok(None);
        }
        let hash = self.sim.hash();
        if EXPECTED.get(focused / 180 - 1) != Some(&hash) {
            return Err(format!(
                "unexpected simulation hash at pair {focused}: {hash}"
            ));
        }
        Ok(Some(hash))
    }

    pub fn new() -> Result<Self, String> {
        Ok(Self {
            sim: Sim::new::<Tracking>((), 0, Identity::default())
                .map_err(|e| format!("tracking simulation: {e:?}"))?,
            clock: Default::default(),
            origin: None,
            vertices: Vec::new(),
        })
    }
    pub fn update(&mut self, input: XrInput, time: i64) -> Result<&[u8], String> {
        input.queue(&mut self.sim)?;
        self.sim.step(self.clock.steps(time, 120));
        let sample = *self.sim.world().resource::<XrInput>();
        self.vertices.clear();
        if self.origin.map(|(count, _)| count) != Some(input.recenters) {
            if !input.head_tracked {
                return Ok(&[]);
            }
            let f = input.head.forward();
            self.origin = Some((
                input.recenters,
                XrPose {
                    position: input.head.position,
                    rotation: Quat::from_rotation_y(atan2(-f.x, -f.z)),
                },
            ));
        }
        let base = self.origin.unwrap().1;
        let mut block = |x, y, z, w, h, d, color| {
            cube(
                &mut self.vertices,
                base,
                Vec3::new(x, y, z),
                Vec3::new(w, h, d),
                color,
            )
        };
        block(0., -1.61, 0., 8., 0.02, 8., [0.031, 0.065, 0.095]);
        for i in -7..=7 {
            let p = i as f32 * 0.5;
            block(p, -1.597, 0., 0.009, 0.004, 7., [0.07, 0.19, 0.23]);
            block(0., -1.597, p, 7., 0.004, 0.009, [0.07, 0.19, 0.23]);
        }
        for (i, color) in [[0.05, 0.71, 0.83], [0.99, 0.53, 0.12], [0.95, 0.18, 0.31]]
            .into_iter()
            .enumerate()
        {
            let x = (i as f32 - 1.) * 0.56;
            let z = [-1.5, -1.08, -1.84][i];
            let y = [-0.06, -0.23, 0.1][i];
            block(
                x,
                (y - 1.76) * 0.5,
                z,
                0.23,
                y + 1.44,
                0.23,
                [0.14, 0.21, 0.31],
            );
            block(x, y - 0.16, z, 0.26, 0.018, 0.26, color);
            block(x, y, z, 0.21, 0.21, 0.21, color);
        }
        for (i, hand) in sample.hands.iter().enumerate() {
            let current = input.hands[i];
            if !hand.tracked
                || !hand.active
                || !current.tracked
                || !current.active
                || input.recenters != sample.recenters
            {
                continue;
            }
            let color = if hand.trigger > 0.5 || hand.down(XrButton::Trigger) {
                [0.16, 1., 0.31]
            } else if i == 0 {
                [0.02, 0.72, 1.]
            } else {
                [1., 0.22, 0.12]
            };
            cube(
                &mut self.vertices,
                hand.grip,
                Vec3::ZERO,
                Vec3::new(0.057, 0.074, 0.125),
                color,
            );
            cube(
                &mut self.vertices,
                hand.aim,
                Vec3::new(0., 0., -0.31),
                Vec3::new(0.006, 0.006, 0.6),
                color,
            );
        }
        Ok(&self.vertices)
    }
}

// Six flat-shaded faces, wound outwards. All positions are in metres.
fn cube(out: &mut Vec<u8>, pose: XrPose, center: Vec3, extent: Vec3, color: [f32; 3]) {
    let [x, y, z] = [
        Vec3::X * extent.x * 0.5,
        Vec3::Y * extent.y * 0.5,
        Vec3::Z * extent.z * 0.5,
    ];
    for (normal, u, v) in [
        (x, y, z),
        (-x, z, y),
        (y, z, x),
        (-y, x, z),
        (z, x, y),
        (-z, y, x),
    ] {
        let light = 0.42
            + 0.58
                * pose
                    .rotation
                    .rotate(normal.normalize())
                    .dot(Vec3::new(-0.4, 0.75, 0.52))
                    .max(0.);
        let p = center + normal;
        for point in [
            p - u - v,
            p + u - v,
            p + u + v,
            p - u - v,
            p + u + v,
            p - u + v,
        ] {
            let world = pose.point(point);
            for value in [
                world.x,
                world.y,
                world.z,
                color[0] * light,
                color[1] * light,
                color[2] * light,
            ] {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_trigger_changes_one_hand_and_tracking_loss_hides_it() {
        let mut room = Room::new().unwrap();
        let mut input = XrInput {
            head_tracked: true,
            ..Default::default()
        };
        let empty = room.update(input, 0).unwrap().to_vec();
        input.hands[1].tracked = true;
        input.hands[1].active = true;
        let idle = room.update(input, 10_000_000).unwrap().to_vec();
        assert!(idle.len() > empty.len());
        input.hands[1].trigger = 1.;
        let held = room.update(input, 20_000_000).unwrap();
        assert_ne!(held, idle);
        assert_eq!(&held[..empty.len()], empty);
        input.hands[1].trigger = 0.;
        assert_eq!(room.update(input, 30_000_000).unwrap(), idle);
        input.hands[1].tracked = false;
        assert_eq!(room.update(input, 31_000_000).unwrap(), empty);
    }

    // The separate-eye probes on Quest and Windows used this input with a
    // synthetic clock. One unfocused projection preceded the focused pairs.
    #[test]
    fn scripted_room_matches_live_checkpoints() {
        let mut room = Room::new().unwrap();
        let mut checks = 0;
        for n in std::iter::once(0).chain(0..PAIRS) {
            let (input, time) = scripted(n);
            assert!(!room.update(input, time).unwrap().is_empty());
            checks += usize::from(room.checkpoint(n + 1).unwrap().is_some());
        }
        assert_eq!(checks, 8);
    }

    #[test]
    fn wrong_input_refuses_the_first_checkpoint() {
        let room = Room::new().unwrap();
        assert!(room.checkpoint(180).is_err());
    }

    #[test]
    fn room_stays_in_place_until_recenter() {
        let mut room = Room::new().unwrap();
        let mut input = XrInput {
            head_tracked: true,
            ..Default::default()
        };
        let origin = room.update(input, 0).unwrap().to_vec();
        input.head.position.x = 0.2;
        assert_eq!(room.update(input, 10_000_000).unwrap(), origin);
        input.recenters = 1;
        assert_ne!(room.update(input, 20_000_000).unwrap(), origin);
    }
}
