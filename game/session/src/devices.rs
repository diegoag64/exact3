//! The rules between a device event and the inputs a world admits (LLP 1183.000 F3,
//! F5): player zero's keyboard and pointer and each gamepad as connections of one
//! hub under the game's bindings, the tick an event is stamped with, a pointer in
//! view units, what is held, the release when focus is lost, and what is kept
//! across a load (a new lifetime) or a rewind (a stamp earlier than the last). A
//! host that takes device events installs them ([`Session::devices`]); a page links
//! none of it.
#[cfg(not(target_arch = "wasm32"))]
use crate::panicked;
#[cfg(any(test, all(target_arch = "wasm32", not(debug_assertions))))]
use crate::refusal::make_data;
use crate::{refusal, Refusal, Seed, Session};
pub use data::{At, DeviceEvent, Held, Pad};
use exact_game_core::{InputEvent, Lifetime, Player, Pointer, PointerPhase as Phase, Sim, Tick};
pub use exact_game_input::{Bindings, GamepadAxis, GamepadButton, PointerButton};
use exact_game_input::{ConnectionId, Device, Hub, HubError, HubFault, RawEvent};
use std::any::Any;
#[cfg(not(target_arch = "wasm32"))]
use std::panic::{catch_unwind, AssertUnwindSafe};

mod data;

const KEYS: ConnectionId = ConnectionId(1);
const MOUSE: ConnectionId = ConnectionId(2);

/// Gamepad `index`'s connection, after the keyboard's and the pointer's.
fn pad(index: u32) -> ConnectionId {
    ConnectionId(3 + u64::from(index))
}

/// What a session that takes device events keeps: the hub, what is held (the pads
/// joined among it), the world's lifetime, the last event's tick, and the seed.
struct Devices {
    hub: Hub,
    held: Vec<Held>,
    /// What the hub made of one event, reused so a pointer's move allocates nothing.
    out: Vec<InputEvent>,
    world: Lifetime,
    last: Tick,
    seed: Option<Seed>,
}

impl Devices {
    fn seeded(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    /// Starts the hub over at `at`, the keyboard and the pointer joined, and tells
    /// it `held`, admitting nothing unless `admit` (a seed): the world holds it.
    fn restart(&mut self, at: Tick, held: Vec<Held>, admit: bool) {
        self.hub = Hub::new(self.hub.bindings().clone());
        self.held.clear();
        self.connect(KEYS, Device::keyboard("keys"), Player(0), at);
        self.connect(MOUSE, Device::pointer("mouse"), Player(0), at);
        let as_read = self.seeded(Seed::ContactResumedAsRead);
        let one = self.seeded(Seed::PadsResumedOnePlayer);
        for held in held {
            if let Held::Pad(i, player) = held {
                let player = [player, Player(0)][usize::from(one)];
                self.connect(pad(i), Device::gamepad("pad"), player, at);
            } else if let Some((id, raw)) = held.told(as_read) {
                let made = self.hub.raw(id, raw, at);
                self.out.extend(made.into_iter().filter(|_| admit));
            }
            self.held.push(held);
        }
    }

    fn connect(&mut self, id: ConnectionId, device: Device, player: Player, at: Tick) {
        let joined = self.hub.join(id, device, Some(player), at);
        joined.expect("each connection is joined once, in tick order");
    }

    /// The pads joined, holding nothing: what a load or a loss of focus keeps.
    fn pads(&self) -> Vec<Held> {
        let joined = self.held.iter().filter(|h| matches!(h, Held::Pad(..)));
        joined.cloned().collect()
    }

    /// Keeps what a raw event of connection `id` leaves held, and gives the hub it.
    fn raw(&mut self, id: ConnectionId, raw: RawEvent, at: Tick) {
        self.keep(id, &raw);
        let on_keys = id.0 > MOUSE.0 && self.seeded(Seed::PadOnKeys);
        let id = [id, KEYS][usize::from(on_keys)];
        match self.seeded(Seed::RawAllocates) {
            true => self.out.extend(self.hub.raw(id, raw, at)),
            false => self.hub.raw_into(id, raw, at, &mut self.out),
        }
    }

    /// Keeps what a raw event leaves held, as the hub keeps it: a contact from its
    /// first down, at its latest position, until it ends.
    fn keep(&mut self, id: ConnectionId, raw: &RawEvent) {
        let RawEvent::Pointer(pointer) = raw else {
            let Some((held, down)) = Held::read(id, raw) else {
                return;
            };
            let unheld = match held {
                Held::PadButton(..) => self.seeded(Seed::PadButtonsNotHeld),
                Held::PadAxis(..) => self.seeded(Seed::PadAxesNotHeld),
                _ => false,
            };
            if !unheld {
                self.held.retain(|h| !h.same(&held));
                self.held.extend(down.then_some(held));
            }
            return;
        };
        let at = self.held.iter().position(|h| matches!(h, Held::Contact(_)));
        let pressed = self.seeded(Seed::ContactKeepsPress);
        match (at, pointer.phase) {
            (None, Phase::Down) => self.held.push(Held::Contact(*pointer)),
            (Some(at), Phase::Up | Phase::Cancel) => drop(self.held.remove(at)),
            (Some(at), _) if !pressed => self.held[at] = Held::Contact(*pointer),
            _ => {}
        }
    }

    /// A gamepad's event: a refusal for a pad that joins twice or is not joined.
    fn pad(&mut self, index: u32, event: Pad, at: Tick) -> Result<(), Refusal> {
        let joined = self.held.iter().any(|h| h.pad() == Some(index));
        let raw = match event {
            Pad::Joined(_) if joined => return Err(pad_joined(index)),
            Pad::Joined(player) => {
                self.held.push(Held::Pad(index, player));
                self.connect(pad(index), Device::gamepad("pad"), player, at);
                return Ok(());
            }
            _ if !joined => return Err(pad_absent(index)),
            Pad::Left => {
                let kept = self.seeded(Seed::LeftPadHeld);
                self.held.retain(|h| kept || h.pad() != Some(index));
                let released = self.hub.leave(pad(index), at).map_err(hub_refused)?;
                let forgets = self.seeded(Seed::LeaveForgets);
                self.out.extend(released.into_iter().filter(|_| !forgets));
                return Ok(());
            }
            Pad::Button(button, down) => RawEvent::GamepadButton { button, down },
            Pad::Axis(axis, value) => RawEvent::GamepadAxis { axis, value },
        };
        self.raw(pad(index), raw, at);
        Ok(())
    }

    /// A loss of focus releases everything held; the pads stay joined.
    fn focus(&mut self, focused: bool, at: Tick) {
        if focused || self.seeded(Seed::FocusKeepsHeld) {
            return;
        }
        let pads = self.pads();
        let ids = pads.iter().filter_map(Held::pad).map(pad);
        for id in [KEYS, MOUSE].into_iter().chain(ids) {
            self.out.extend(self.hub.lost(id, at));
        }
        self.restart(at, pads, false);
    }
}

/// Device rules under `bindings` for `sim`, holding nothing.
pub(crate) fn installed(bindings: Bindings, sim: &Sim) -> Box<dyn Any> {
    let (hub, held, out, seed) = (Hub::new(bindings), vec![], vec![], None);
    let (world, last) = (sim.lifetime().clone(), sim.tick());
    let mut rules = Devices {
        hub,
        held,
        out,
        world,
        last,
        seed,
    };
    rules.restart(last, vec![], false);
    Box::new(rules)
}

/// Forgets what is held, as a load does (a seed of a device rebuilt).
#[cfg(debug_assertions)]
pub(crate) fn forget(s: &mut Session) {
    let at = s.stamp();
    if let Ok(rules) = s.rules() {
        rules.restart(at, rules.pads(), false);
    }
}

/// Sixty-fourths of a point, a half toward positive infinity as a page's
/// `Math.round` takes it; `away` rounds a half away from zero instead (a seed).
fn units(points: f64, away: bool) -> i32 {
    let (v, up) = (points * 64.0, |v: f64| v - v.floor() >= 0.5);
    [v.floor() + f64::from(u8::from(up(v))), v.round()][usize::from(away)] as i32
}

crate::refusal::refusals! { pub(crate),
    no_devices() = "E0180": "the session takes no device input; fix: install the game's bindings with `devices` first";
    pad_joined(index: u32) = "E0181": "gamepad {index} is joined; fix: leave it before it joins again";
    pad_absent(index: u32) = "E0182": "gamepad {index} is not joined; fix: join it first";
    bindings_refused(error: String) = "E0183": "{error}";
}

fn hub_refused(error: HubError) -> Refusal {
    bindings_refused(error.to_string())
}

impl Session {
    /// The device rules, following the world first: a load starts them over with
    /// the pads joined (the host resumes what its save held), and a rewind keeps
    /// what is held.
    fn rules(&mut self) -> Result<&mut Devices, Refusal> {
        let (at, seed) = (self.stamp(), self.seed);
        let sim = self.sim.as_ref().expect("checked ready");
        let rules = self.devices.as_mut().ok_or_else(no_devices)?;
        let rules: &mut Devices = rules.downcast_mut().expect("the session's devices");
        rules.seed = seed;
        if rules.world != *sim.lifetime() && !rules.seeded(Seed::LoadKeepsDevices) {
            rules.world = sim.lifetime().clone();
            rules.restart(at, rules.pads(), false);
        } else if at < rules.last {
            let held = match rules.seeded(Seed::RewindForgetsHeld) {
                true => rules.pads(),
                false => std::mem::take(&mut rules.held),
            };
            rules.restart(at, held, false);
        }
        rules.last = at;
        Ok(rules)
    }

    /// The device rules, if they are of the world there is now.
    fn rules_ref(&self) -> Option<&Devices> {
        let rules: &Devices = self.devices.as_ref()?.downcast_ref()?;
        let sim = self.sim.as_ref()?;
        (rules.world == *sim.lifetime()).then_some(rules)
    }

    /// The tick a device event is admitted at: the next to run.
    fn stamp(&self) -> Tick {
        let next = self.sim.as_ref().expect("checked ready").tick().0;
        Tick(next + u64::from(self.seeded(Seed::StampLate)))
    }

    /// Admits what the hub made of an event, at the tick it was stamped with.
    fn admit(&mut self) -> Result<(), Refusal> {
        let mut out = std::mem::take(&mut self.rules()?.out);
        for event in out.drain(..) {
            let admitted = self.sim_mut().input(event);
            admitted.map_err(refusal::refused_error)?;
            self.nudged = true;
        }
        self.rules()?.out = out;
        Ok(())
    }

    /// Installs the device rules under `bindings`, the game's statement of them:
    /// from now on the session takes device events, and nothing is held. A session
    /// none are installed on refuses every device event.
    pub fn devices(&mut self, bindings: Bindings) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let sim = s.sim.as_ref().expect("checked ready");
            s.devices = Some(installed(bindings, sim));
            if s.seeded(Seed::HubScansAll) {
                s.rules()?.hub.inject_fault(HubFault::ScanAll);
            }
            Ok(())
        })
    }

    /// Admits what a device event means under the bindings, stamped with the next
    /// tick. Refuses an event when no device rules are installed, a pad that joins
    /// twice, and an event of a pad not joined.
    pub fn device(&mut self, event: DeviceEvent) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let at = s.stamp();
            let (id, raw) = match event {
                DeviceEvent::Key(code, down) => (KEYS, RawEvent::Key { code, down }),
                DeviceEvent::Button(button, down) => {
                    (MOUSE, RawEvent::PointerButton { button, down })
                }
                DeviceEvent::Pointer(pointer) => (MOUSE, RawEvent::Pointer(s.pointer(pointer)?)),
                DeviceEvent::Focus(focused) => {
                    s.rules()?.focus(focused, at);
                    return s.admit();
                }
                DeviceEvent::Pad(index, event) => {
                    s.rules()?.pad(index, event, at)?;
                    return s.admit();
                }
            };
            s.rules()?.raw(id, raw, at);
            s.admit()
        })
    }

    /// The pointer in sixty-fourths of a point of its view, from the view's size.
    fn pointer(&self, at: At) -> Result<Pointer, Refusal> {
        let seat = self.seat(at.view)?;
        let away = self.seeded(Seed::PointerRoundsAway);
        let points = |i: usize| (at.at[i] - at.origin[i]) / at.ratio;
        let size = [seat.size.width, seat.size.height];
        Ok(Pointer {
            position: [0, 1].map(|i| units(points(i), away)),
            view_size: size.map(|v| units(f64::from(v), away) as u32),
            view: at.view.0,
            phase: at.phase,
            ray: None,
        })
    }

    /// Replaces the bindings at the next tick, admitting there the releases of what
    /// they no longer bind as it was. Refuses bindings that overlap.
    pub fn rebind(&mut self, bindings: Bindings) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let at = s.stamp();
            let rules = s.rules()?;
            let released = rules.hub.rebind(bindings, at).map_err(hub_refused)?;
            let dropped = rules.seeded(Seed::RebindDropsReleases);
            rules.out.extend(released.into_iter().filter(|_| !dropped));
            let (hub, axes) = (&rules.hub, rules.seeded(Seed::RebindKeepsAxes));
            let axis = |held: &Held| axes && matches!(held, Held::PadAxis(..));
            rules.held.retain(|held| held.kept(hub) || axis(held));
            s.admit()
        })
    }

    /// What the rules hold, each as they last read it; none when no rules are
    /// installed.
    pub fn held(&self) -> &[Held] {
        self.rules_ref().map_or(&[], |rules| &rules.held)
    }

    /// Starts the rules over and tells them what a save's resume data says was held,
    /// as the rules of the run that saved last read it. The world already holds what
    /// they pressed, so nothing is admitted. Refuses resume data that joins a pad
    /// twice or holds a control of a pad it has not joined, changing nothing.
    pub fn resume(&mut self, held: Vec<Held>) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let at = s.stamp();
            let rules = s.rules()?;
            if !rules.seeded(Seed::ResumeDataUnchecked) {
                data::check(&held)?;
            }
            let admits = rules.seeded(Seed::ResumeAdmits);
            rules.restart(at, held, admits);
            s.admit()
        })
    }
}
