//! Ordered particle places, linked by a caller of the look report.
use super::*;
use exact_game_core::math::{atan2, sin_cos};
use exact_game_fx::{Particle, Particles as Reading, Time};
use exact_game_render_core::Placed;

impl Sprites {
    /// Adds particles and their CPU look report; drawing-only installations omit the evaluator.
    pub fn particles_reported_with(self, effects: impl Content, options: ParticleOptions) -> Self {
        if effects.regions() {
            self.particle_content::<true, true>(effects, options)
        } else {
            self.particle_content::<false, true>(effects, options)
        }
    }
}
impl<const HISTORY: bool, const REGIONS: bool, const REPORT: bool, const FILES: bool>
    Particles<HISTORY, REGIONS, REPORT, FILES>
{
    pub(super) fn report_kind(
        &self,
        view: &ViewMath,
        out: &mut Reported<'_>,
        layers: Option<&dyn layers::Pictures>,
    ) -> bool {
        let scope = out.view();
        for scope in self.scopes.iter().filter(|s| s.view == scope) {
            for held in &scope.rows {
                if held.payload.is_none() && held.part == PART {
                    out.reject(&held.owner, "particle budget: raise slots or ring entries");
                }
            }
        }
        if !REPORT {
            return self.other.report(view, out, layers);
        }
        match layers {
            Some(source) => self.report_with(view, out, source),
            None => self.report_with(view, out, &()),
        }
        true
    }
    #[inline(never)]
    fn report_with(
        &self,
        view: &ViewMath,
        out: &mut Reported<'_>,
        source: &dyn crate::report::Sample,
    ) {
        let scope = self.scopes.iter().find(|s| s.view == out.view());
        let (tick, phase) = out.frame_time();
        let time = Time {
            tick: Tick(tick.0.saturating_sub(u64::from(phase != 1.0))),
            phase: if tick.0 == 0 || phase == 1.0 {
                0
            } else {
                (phase * 256.0) as u8
            },
        };
        out.each_many(|posed, append| {
            if posed.record.words[1] & 15 != KIND {
                let place = if self.other.pixel_art() {
                    pixel::place_one(view, posed, source)
                } else {
                    crate::report::place_one(view, posed, source)
                };
                if let Some(place) = place {
                    append(place, None);
                }
                return;
            }
            let Some(scope) = scope else {
                return;
            };
            let at = scope.rows.partition_point(|h| &h.owner < posed.owner);
            let held = scope.rows[at..]
                .iter()
                .take_while(|h| &h.owner == posed.owner)
                .find(|h| h.payload == posed.record.payload)
                .expect("drawn generation retained");
            let effect = particle_effect(&self.table, held.look.effect);
            let reading = Reading {
                effect,
                look: &held.look,
                owner: posed.owner,
                pose: posed.pose,
                ring: held.history.as_ref().filter(|_| HISTORY),
                dimensions: 2,
            };
            for slot in 0..effect.slots {
                if let Some(mut particle) = checked(reading.at(slot, time)) {
                    let pivot = if REGIONS
                        && matches!(
                            self.table.rows()[held.look.effect.0 as usize].0.definition,
                            Definition::Framed(..)
                        ) {
                        let base = held.look.effect.0 as usize * 4;
                        let offset =
                            u32::from_le_bytes(self.payloads[base + 2][44..48].try_into().unwrap());
                        let frame =
                            &self.payloads[base + offset as usize + particle.frame as usize];
                        match u32::from_le_bytes(frame[44..48].try_into().unwrap()) & 15 {
                            15 => continue,
                            13 => particle.colour = [255, 0, 255, particle.colour[3]],
                            _ => {}
                        }
                        [
                            f32::from_le_bytes(frame[8..12].try_into().unwrap()),
                            f32::from_le_bytes(frame[12..16].try_into().unwrap()),
                        ]
                    } else {
                        [0.5; 2]
                    };
                    if let Some(place) = placed(view, &particle, held.look.layer, pivot) {
                        append(
                            place,
                            Some((
                                particle.size,
                                particle.colour,
                                (particle.birth, particle.phase),
                            )),
                        );
                    }
                }
            }
        });
    }
}
fn placed(view: &ViewMath, particle: &Particle, layer: i32, pivot: [f32; 2]) -> Option<Placed> {
    let speed = (particle.velocity.x * particle.velocity.x
        + particle.velocity.y * particle.velocity.y)
        .sqrt();
    let angle = particle.spin
        + if speed > 0.0 && particle.stretch > 0.0 {
            atan2(particle.velocity.y, particle.velocity.x) - std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
    let (sin, cos) = sin_cos(angle);
    let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for [x, y] in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
        let x = (x - pivot[0]) * particle.size;
        let y = (y - pivot[1]) * particle.size * (1.0 + particle.stretch * speed);
        let corner = particle.position + Vec3::new(x * cos - y * sin, x * sin + y * cos, 0.0);
        let [x, y, _] = view.project(corner)?;
        rect = [
            rect[0].min(x),
            rect[1].min(y),
            rect[2].max(x),
            rect[3].max(y),
        ];
    }
    Some(
        Placed::new(rect, view.project(particle.position)?[2])
            .layer(layer)
            .tint(particle.colour),
    )
}
