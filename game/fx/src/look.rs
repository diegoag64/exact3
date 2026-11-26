use crate::{definition::*, effect::words, Id, Refusal, Table, Tick};
use exact_game_core::{components, Owner};

/// One complete generation; `until` excludes births at that tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Generation {
    pub effect: Id,
    pub burst: bool,
    pub since: Tick,
    pub phase: u8,
    pub until: Option<Tick>,
    pub seed: Option<u32>,
    pub density: f32,
    pub extent: f32,
    pub scale: f32,
    pub tint: [u8; 4],
    pub layer: i32,
    pub key: i32,
    pub order_y: bool,
}
impl Generation {
    pub fn density_word(&self) -> Result<u32, Refusal> {
        if !self.density.is_finite() || !(0.0..=1.0).contains(&self.density) {
            return Err(Refusal::new(
                "FX12",
                "look",
                "density",
                "use density in 0..1",
            ));
        }
        Ok((self.density * 65536.0 + 0.5) as u32)
    }
    /// Explicit seed, or the owner's canonical address, effect and start; never a scope tick.
    pub fn seed_word(&self, owner: &Owner) -> u32 {
        self.seed.unwrap_or_else(|| {
            let mut seed =
                fx_mix(self.effect.0 ^ self.since.0 as u32) ^ fx_mix((self.since.0 >> 32) as u32);
            match owner {
                Owner::Entity(entity) => {
                    seed = fx_mix(seed ^ entity.index) ^ fx_mix(entity.generation);
                }
                Owner::Instance { scope, key } => {
                    seed = fx_mix(seed ^ scope.0) ^ fx_mix(scope.1);
                    for &byte in key.iter() {
                        seed = fx_mix(seed ^ u32::from(byte));
                    }
                }
            }
            seed
        })
    }
    /// Two 48-byte records, packed explicitly; refuses invalid density, extent or scale.
    pub fn payload(&self, owner: &Owner, ring: Option<(u32, u32)>) -> Result<[u8; 96], Refusal> {
        if !self.extent.is_finite()
            || !self.scale.is_finite()
            || self.extent < 0.0
            || self.scale < 0.0
        {
            return Err(Refusal::new(
                "FX12",
                "look",
                "extent/scale",
                "use finite nonnegative values",
            ));
        }
        let (base, length) = ring.unwrap_or((0, 0));
        let end = self.until.unwrap_or(Tick(0)).0;
        Ok(words([
            self.effect.0,
            u32::from(self.burst),
            self.since.0 as u32,
            (self.since.0 >> 32) as u32,
            u32::from(self.phase),
            end as u32,
            (end >> 32) as u32,
            u32::from(self.until.is_some()),
            self.seed_word(owner),
            self.density_word()?,
            self.extent.to_bits(),
            self.scale.to_bits(),
            u32::from_le_bytes(self.tint),
            self.layer as u32,
            self.key as u32,
            u32::from(self.order_y),
            base,
            length,
            0,
            0,
            0,
            0,
            0,
            0,
        ]))
    }
    pub fn deadline(&self, table: &Table) -> Result<Tick, Refusal> {
        let row = table.effect(self.effect)?;
        let end = if self.burst {
            Some(self.since)
        } else {
            self.until
        };
        Ok(Tick(end.map_or(u64::MAX, |t| {
            t.0.saturating_add(u64::from(row.longest) + 1 + u64::from(self.phase != 0))
        })))
    }
}
/// One emitter and at most one complete earlier generation. No particle is simulation state.
#[derive(Clone, Debug, PartialEq)]
pub struct Emit {
    pub now: Generation,
    pub earlier: Option<Generation>,
}
impl Emit {
    pub const fn stream(effect: Id) -> Self {
        Self {
            now: Generation {
                effect,
                burst: false,
                since: Tick(0),
                phase: 0,
                until: None,
                seed: None,
                density: 1.0,
                extent: 1.0,
                scale: 1.0,
                tint: [255; 4],
                layer: 0,
                key: 0,
                order_y: false,
            },
            earlier: None,
        }
    }
    pub const fn burst(effect: Id) -> Self {
        let mut emit = Self::stream(effect);
        emit.now.burst = true;
        emit
    }
    pub const fn at(mut self, tick: Tick) -> Self {
        self.now.since = tick;
        self
    }
    pub const fn since(self, tick: Tick) -> Self {
        self.at(tick)
    }
    pub const fn until(mut self, tick: Tick) -> Self {
        self.now.until = Some(tick);
        self
    }
    pub const fn seed(mut self, seed: u32) -> Self {
        self.now.seed = Some(seed);
        self
    }
    pub const fn earlier(mut self, earlier: Self) -> Self {
        self.earlier = Some(earlier.now);
        self
    }
    pub const fn phase(mut self, phase: u8) -> Self {
        self.now.phase = phase;
        self
    }
    pub const fn density(mut self, density: f32) -> Self {
        self.now.density = density;
        self
    }
    pub const fn extent(mut self, extent: f32) -> Self {
        self.now.extent = extent;
        self
    }
    pub const fn scale(mut self, scale: f32) -> Self {
        self.now.scale = scale;
        self
    }
    pub const fn tint(mut self, tint: [u8; 4]) -> Self {
        self.now.tint = tint;
        self
    }
    pub const fn layer(mut self, layer: i32) -> Self {
        self.now.layer = layer;
        self
    }
    pub const fn key(mut self, key: i32) -> Self {
        self.now.key = key;
        self
    }
    pub const fn order_y(mut self) -> Self {
        self.now.order_y = true;
        self
    }
}
/// A trail declaration. Its points and deadline belong to presentation history.
#[derive(Clone, Debug, PartialEq)]
pub struct Trail {
    pub effect: Id,
    pub layer: i32,
    pub key: i32,
}
impl Trail {
    pub const fn of(effect: Id) -> Self {
        Self {
            effect,
            layer: 0,
            key: 0,
        }
    }
    /// One 48-byte record: three little endian words and a zero tail.
    pub fn payload(&self) -> [u8; 48] {
        words([self.effect.0, self.layer as u32, self.key as u32])
    }
}
components! { looks: [Emit, Trail], }
