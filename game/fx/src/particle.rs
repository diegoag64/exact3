use crate::{definition::*, Compiled, Generation, Refusal, Ring, Tick};
use exact_game_core::{
    math::{Pose, Vec3},
    sampling::{exact_track_colour, exact_track_f32},
    Owner,
};

/// Hostless report. A CPU upload of these numeric fields is 64 bytes a particle.
#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    pub slot: u32,
    pub birth: Tick,
    pub phase: u8,
    pub generation: u32,
    pub position: Vec3,
    pub velocity: Vec3,
    pub size: f32,
    pub colour: [u8; 4],
    pub frame: u32,
    pub spin: f32,
    pub stretch: f32,
}
/// Displayed tick and sub-tick byte. The renderer subtracts its one-tick presentation lag.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    pub tick: Tick,
    pub phase: u8,
}
/// Immutable inputs to deriving one generation, in two or three dimensions.
pub struct Particles<'a> {
    pub effect: &'a Compiled,
    pub look: &'a Generation,
    pub owner: &'a Owner,
    pub pose: Pose,
    pub ring: Option<&'a Ring>,
    pub dimensions: u32,
}
impl Particles<'_> {
    /// Derives one slot, or nothing before birth, after death or when density refuses it.
    pub fn at(&self, slot: u32, time: Time) -> Result<Option<Particle>, Refusal> {
        let row = self.effect;
        let look = self.look;
        let e = row.effect;
        if look.burst != (e.count != 0) || !(2..=3).contains(&self.dimensions) {
            return Err(Refusal::new(
                "FX12",
                row.name,
                "kind/dimensions",
                "match the effect kind and use 2 or 3 dimensions",
            ));
        }
        let density = look.density_word()?;
        if slot >= row.slots {
            return Ok(None);
        }
        let offset = if look.burst {
            0
        } else {
            fx_offset(slot, row.q, row.m)
        };
        let end = look.until.unwrap_or(Tick(0)).0;
        let compute = |quotient| {
            fx_slot(
                time.tick.0 as u32,
                (time.tick.0 >> 32) as u32,
                u32::from(time.phase),
                look.since.0 as u32,
                (look.since.0 >> 32) as u32,
                u32::from(look.phase),
                end as u32,
                (end >> 32) as u32,
                look.until.is_some(),
                offset,
                row.period,
                look.burst,
                quotient,
            )
        };
        let age_steps = compute(false);
        if age_steps == u32::MAX {
            return Ok(None);
        }
        let generation = compute(true);
        let phase = (u32::from(time.phase) + 256 - (age_steps & 255)) & 255;
        let birth = Tick(
            time.tick.0
                - u64::from(age_steps >> 8)
                - u64::from(u32::from(time.phase) < (age_steps & 255)),
        );
        let (birth_pose, density) = self.ring.map_or((self.pose, density), |r| {
            r.birth(birth, phase as u8, self.pose, density)
        });
        let seed = look.seed_word(self.owner);
        let draw = |channel| fx_draw(seed, slot, generation, channel);
        if !fx_admit(draw(0), density) {
            return Ok(None);
        }
        let life = fx_life(e.life, e.jitter, draw(1));
        let age = age_steps as f32 / 256.0;
        if age >= life {
            return Ok(None);
        }
        let fraction = age / life;
        let seconds = age / row.hz as f32;
        let mut position = [0.0; 3];
        let mut velocity = [0.0; 3];
        for axis in 0..3 {
            let initial = fx_initial(
                seed,
                slot,
                generation,
                axis as u32,
                self.dimensions,
                e.spread,
                e.speed[0],
                e.speed[1],
            );
            position[axis] = fx_place(
                seed,
                slot,
                generation,
                axis as u32,
                self.dimensions,
                e.shape.kind,
                e.shape.extents[0],
                e.shape.extents[1],
                e.shape.extents[2],
                look.extent,
                initial,
                e.gravity[axis],
                e.drag,
                seconds,
            );
            velocity[axis] = fx_velocity(initial, e.gravity[axis], e.drag, seconds);
        }
        let frame = e.picture.map_or(u32::MAX, |(first, frames)| {
            fx_frame(first, frames, fraction)
        });
        let colour = exact_track_colour(
            u32::from_le_bytes(e.colour[0]),
            u32::from_le_bytes(e.colour[1]),
            fraction,
            e.colour_curve as u32,
        )
        .to_le_bytes();
        let pose = if e.world { birth_pose } else { self.pose };
        Ok(Some(Particle {
            slot,
            birth,
            phase: phase as u8,
            generation,
            position: pose.transform(Vec3::new(position[0], position[1], position[2])),
            velocity: pose
                .rotation
                .rotate(Vec3::new(velocity[0], velocity[1], velocity[2]) * pose.scale),
            size: exact_track_f32(e.size[0], e.size[1], fraction, e.size_curve as u32) * look.scale,
            colour: fx_tint(u32::from_le_bytes(colour), u32::from_le_bytes(look.tint))
                .to_le_bytes(),
            frame,
            spin: e.spin * seconds,
            stretch: e.stretch,
        }))
    }
}
