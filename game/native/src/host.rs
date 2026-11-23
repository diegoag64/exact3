//! One world, its renderer and its views, driven by plain calls and holding no
//! window, clock or device.
use crate::{Seed, VIEW};
use exact_game_core::{Game, Identity, InputEvent, Refused, Settings, Sim, Size, View, ViewId};
use exact_game_render_core::{LookReport, Renderer, HANDLE_BASE, TARGET_FORMAT};
use exact_gpu_device::{Command, Frame, Handle, Kind, PresentTarget, SampleCount, SurfaceId};
use exact_gpu_device::{TextureDesc, TextureUsage};

/// What a host gives a world: the game's identity, its args, its seed and the
/// producers that draw it.
pub struct Start<G: Game> {
    identity: Identity,
    args: G::Args,
    seed: u64,
    producers: fn(&mut Renderer),
}

impl<G: Game> Clone for Start<G> {
    fn clone(&self) -> Self {
        Start {
            args: self.args.clone(),
            ..*self
        }
    }
}

impl<G: Game> Start<G> {
    /// A world of `args` for the game of `identity`: the digests of its logic and
    /// its simulation content (LLP 1183.000 F7), which its saves carry and a load
    /// checks. Its seed is zero and it draws nothing until given producers.
    pub fn new(identity: Identity, args: G::Args) -> Self {
        Start {
            identity,
            args,
            seed: 0,
            producers: |_| {},
        }
    }

    pub fn seed(self, seed: u64) -> Self {
        Start { seed, ..self }
    }

    pub fn producers(self, producers: fn(&mut Renderer)) -> Self {
        Start { producers, ..self }
    }

    pub fn args(&self) -> &G::Args {
        &self.args
    }

    fn sim(&self, seed: Option<Seed>) -> Result<Sim, String> {
        let dropped = cfg!(debug_assertions) && seed == Some(Seed::IdentityDropped);
        let identity = [self.identity, Identity::default()][usize::from(dropped)];
        Sim::new::<G>(self.args.clone(), self.seed, identity).map_err(|e| e.to_string())
    }
}

/// A view, its size in points and pixels a point, and the target it draws to.
pub struct Seat {
    pub view: View,
    pub size: Size,
    pub scale: f32,
    target: Handle<()>,
}

/// One `Sim`, one `Renderer` with the game's producers, and the views. Each view
/// draws to a target texture of its own, made before the frame after an attach
/// or a resize; the old one is destroyed after the frame that last drew to it.
pub struct Host<G: Game> {
    sim: Sim,
    renderer: Renderer,
    seats: Vec<Seat>,
    pending: Vec<Command>,
    targets: u32,
    generation: u32,
    #[doc(hidden)]
    pub seed: Option<Seed>,
    start: Start<G>,
}

impl<G: Game> Host<G> {
    /// Makes the world; refuses a registration the core refuses.
    pub fn new(start: Start<G>) -> Result<Self, String> {
        Self::seeded_new(start, None)
    }

    #[doc(hidden)]
    pub fn seeded_new(start: Start<G>, seed: Option<Seed>) -> Result<Self, String> {
        let mut renderer = Renderer::new(Default::default(), 1, 0);
        (start.producers)(&mut renderer);
        let (sim, seats, pending, targets, generation) = (start.sim(seed)?, vec![], vec![], 0, 1);
        Ok(Host {
            sim,
            renderer,
            seats,
            pending,
            targets,
            generation,
            seed,
            start,
        })
    }

    pub(crate) fn seeded(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    pub fn sim(&self) -> &Sim {
        &self.sim
    }

    fn at(&self, id: ViewId) -> Result<usize, String> {
        let at = self.seats.iter().position(|s| s.view.id() == id);
        at.ok_or_else(|| format!("view {} is not attached; fix: attach it first", id.0))
    }

    /// A view, its size and its scale.
    pub fn seat(&self, id: ViewId) -> Result<&Seat, String> {
        Ok(&self.seats[self.at(id)?])
    }

    /// The pixels a view of `[width, height]` points at `scale` pixels a point
    /// draws; refuses a side of no pixels or more than 8192.
    pub fn pixels(points: [f32; 2], scale: f32) -> Result<[u32; 2], String> {
        Ok(View::new(VIEW, Self::checked(points, scale)?, scale).size_pixels())
    }

    fn checked([width, height]: [f32; 2], scale: f32) -> Result<Size, String> {
        let pixels = |v: f32| (v * scale + 0.5) as u32;
        let fits = |v: f32| v.is_finite() && v > 0. && (1..=8192).contains(&pixels(v));
        if fits(width) && fits(height) && scale.is_finite() && scale > 0. {
            return Ok(Size { width, height });
        }
        let fix = "fix: give 1 to 8192 pixels a side";
        Err(format!("{width}x{height} at scale {scale} refused; {fix}"))
    }

    fn make_target(&mut self, at: usize) -> Result<(), String> {
        if self.targets + 1 >= HANDLE_BASE {
            return Err("targets exhausted; fix: open a new host from a save".into());
        }
        let points = self.seeded(Seed::TargetInPoints);
        let seat = &mut self.seats[at];
        seat.target = Handle::new(self.targets, self.generation);
        self.targets += 1;
        let [width, height] = match points {
            true => [seat.size.width as u32, seat.size.height as u32],
            false => seat.view.size_pixels(),
        };
        let usage = TextureUsage::RENDER_ATTACHMENT
            | TextureUsage::COPY_SRC
            | TextureUsage::TEXTURE_BINDING;
        let size = exact_gpu_device::Size { width, height };
        let (format, samples) = (TARGET_FORMAT, SampleCount::One);
        let handle = Handle::new(seat.target.index, seat.target.generation);
        let desc = TextureDesc {
            size,
            format,
            samples,
            usage,
        };
        self.pending.push(Command::CreateTexture(handle, desc));
        Ok(())
    }

    fn sync(&mut self, n: u64) {
        let mut views: Vec<&mut View> = self.seats.iter_mut().map(|s| &mut s.view).collect();
        self.renderer
            .advance(&mut self.sim, &mut views, n, &Settings::default());
    }

    /// Attaches a view of `[width, height]` points at `scale` pixels a point.
    pub fn attach(&mut self, id: ViewId, points: [f32; 2], scale: f32) -> Result<(), String> {
        if self.at(id).is_ok() {
            return Err(format!("view {} is attached; fix: resize it instead", id.0));
        }
        let (size, target) = (Self::checked(points, scale)?, Handle::new(0, 0));
        let view = View::new(id, size, scale);
        self.seats.push(Seat {
            view,
            size,
            scale,
            target,
        });
        self.make_target(self.seats.len() - 1)?;
        self.sync(0);
        Ok(())
    }

    /// Follows a new size or scale: the old target is retired in submission order
    /// and a new one is made before the next frame draws to it.
    pub fn resize(&mut self, id: ViewId, points: [f32; 2], scale: f32) -> Result<(), String> {
        let (at, size) = (self.at(id)?, Self::checked(points, scale)?);
        let retired = self.renderer.retire(self.target(id)?);
        self.pending.extend(retired.commands);
        self.pending
            .push(Command::Destroy(Kind::Texture, self.seats[at].target));
        let keep = self.seeded(Seed::ResizeIgnoresScale);
        let seat = &mut self.seats[at];
        (seat.size, seat.scale) = (size, [scale, seat.scale][usize::from(keep)]);
        seat.view.resize(size, seat.scale);
        self.make_target(at)?;
        self.sync(0);
        Ok(())
    }

    /// The target a view's frame is presented as.
    pub fn target(&self, id: ViewId) -> Result<PresentTarget, String> {
        let handle = self.seat(id)?.target;
        let texture = Handle::new(handle.index, handle.generation);
        Ok(PresentTarget::Surface {
            surface: SurfaceId(id.0),
            texture,
        })
    }

    /// Admits one event; an event for a tick that has run is refused.
    pub fn input(&mut self, event: InputEvent) -> Result<(), Refused> {
        self.sim.input(event)
    }

    /// Runs `n` ticks, presenting the last two for every view.
    pub fn advance(&mut self, n: u64) {
        self.sync(n);
    }

    /// What the host made or retired since it was last asked, for submission
    /// before the next frame.
    pub fn made(&mut self) -> Frame {
        Frame {
            commands: std::mem::take(&mut self.pending),
            bytes: vec![],
        }
    }

    /// The frame that draws view `id` at `phase` between the last two ticks; a
    /// refusal changes nothing.
    pub fn frame(&mut self, id: ViewId, phase: f32) -> Result<Frame, String> {
        if !(0.0..=1.0).contains(&phase) {
            return Err(format!(
                "phase {phase} refused; fix: give a phase from 0 to 1"
            ));
        }
        let now = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(0, |t| t.subsec_nanos());
        let phase = [phase, now as f32 / 1e9][usize::from(self.seeded(Seed::WallPhase))];
        let (target, at) = (self.target(id)?, self.at(id)?);
        Ok(self
            .renderer
            .frame(&self.sim, &self.seats[at].view, phase, target))
    }

    /// What view `id` would draw at `phase`, as numbers.
    pub fn report(&self, id: ViewId, phase: f32) -> Result<LookReport, String> {
        Ok(self.renderer.report(&self.sim, &self.seat(id)?.view, phase))
    }

    /// Whether view `id` would draw anything new.
    pub fn wants_frame(&self, id: ViewId) -> bool {
        let seat = self.seat(id);
        seat.is_ok_and(|s| self.renderer.wants_frame(&self.sim, &s.view))
    }

    /// Replaces the world with a save of this game and presents it to every view;
    /// refuses a save of another game's logic or content.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), String> {
        let identity = Sim::inspect(bytes).map_err(|e| e.to_string())?.identity;
        let want = self.start.identity;
        if identity != want && !self.seeded(Seed::LoadAnyIdentity) {
            return Err(format!("the save is of a game with identity {identity:?}, not {want:?}; fix: load a save this game wrote"));
        }
        self.sim = match self.seeded(Seed::LoadStartsOver) {
            true => self.start.sim(self.seed)?,
            false => Sim::load::<G>(bytes).map_err(|e| e.to_string())?,
        };
        self.sync(0);
        Ok(())
    }

    /// After a lost device: every resource is made again in `generation`.
    pub fn rebuild(&mut self, generation: u32) -> Result<(), String> {
        if generation <= self.generation {
            return Err(format!(
                "generation {generation} is stale; fix: rebuild after a recovery"
            ));
        }
        (self.generation, self.pending) = (generation, vec![]);
        self.renderer.rebuild(generation);
        (0..self.seats.len()).try_for_each(|at| self.make_target(at))
    }
}
