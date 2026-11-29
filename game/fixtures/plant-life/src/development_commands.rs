//! Garden commands for a tuning session; none of this module enters a delivery.
use crate::{
    balance, farm, garden, schedule, Census, Fruit, GardenClock, Plant, Plots, Rules, Sky, Weather,
};
use exact_game_core::*;

#[development_commands]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub enum Development {
    /// Plants free seeds and expands to fit, for stress measurements.
    DevFill(#[hint(0..=65536, step = 1, group = "garden")] u32),
    /// Advances garden time to the next occurrence of this hour, running due events.
    SetHour {
        #[hint(0..=23, step = 1, group = "clock")]
        hour: u8,
    },
    /// Keeps this sky until the next scheduled weather change.
    SetWeather { sky: Sky },
    /// Fills the current plots, matures every plant and ripens every fruit at this tick.
    GrowAll,
}

pub fn tick(w: &mut World, input: &Input) {
    let seeded = w.resource::<Rules>().seeded;
    for command in input.development::<Development>() {
        match command {
            Ok(Development::DevFill(n)) => {
                let count = farm::fill(w, n);
                w.cue(
                    crate::NOTE,
                    None,
                    crate::Note::new(crate::What::Filled).count(count.into()),
                );
            }
            Ok(Development::SetHour { hour }) if hour < 24 => {
                let day = balance::seconds(balance::DAY_S);
                let now = schedule::now(w);
                let target = u64::from((hour + 16) % 24) * day / 24;
                let delta = (target + day - now % day) % day;
                w.resource_mut::<GardenClock>().away += delta;
                schedule::run_due(w, seeded, now + delta);
            }
            Ok(Development::SetWeather { sky }) => w.resource_mut::<Weather>().sky = sky,
            Ok(Development::GrowAll) => {
                let size = u32::from(w.resource::<Plots>().size);
                let empty = size * size - w.resource::<Census>().plants;
                farm::fill(w, empty);
                let now = schedule::now(w);
                let mut plants = Vec::new();
                w.query::<&Plant>().for_each_entity(|e, _| plants.push(e));
                for e in plants {
                    if w.require::<Plant>(e).stage < garden::MATURE {
                        let mut p = w.require_mut::<Plant>(e);
                        p.planted = now.saturating_sub(1);
                        p.grow = 1;
                    }
                    while w.require::<Plant>(e).stage < garden::MATURE {
                        let at = w.require::<Plant>(e).next_stage();
                        garden::grow(w, seeded, e, at);
                    }
                }
                let mut fruits = Vec::new();
                w.query::<&Fruit>().for_each_entity(|e, f| {
                    if !f.ripe {
                        fruits.push(e);
                    }
                });
                for e in fruits {
                    w.require_mut::<Fruit>(e).ripe_at = now;
                    garden::ripen_due(w, seeded, e, now);
                }
            }
            _ => {
                w.cue(crate::NOTE, None, crate::Note::new(crate::What::Unreadable));
            }
        }
    }
}
