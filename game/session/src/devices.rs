//! The rules between a device event and the inputs a world admits (LLP 1183.000 F3,
//! F5): player zero's keyboard and pointer and each gamepad as connections of one
//! hub under the game's bindings, the tick an event is stamped with, a pointer in
//! view units, what is held, the release when focus is lost, and the world restored
//! (a load, a rewind) reconciled with the hub. A host that takes device events
//! installs them ([`Session::devices`]); a page links none of it.
#[cfg(not(target_arch = "wasm32"))]
use crate::panicked;
#[cfg(any(test, all(target_arch = "wasm32", not(debug_assertions))))]
use crate::refusal::make_data;
use crate::{Refusal, Seed, Session};
pub use data::{At, DeviceEvent, Held, Pad};
use exact_game_core::{InputEvent, InputKind as K, Lifetime, Player, Pointer};
use exact_game_core::{PointerPhase as Phase, Sim, Tick};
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

/// What a session that takes device events keeps: the hub, its bindings' digest,
/// what is held (the pads joined among it), the world's lifetime, and the seed.
struct Devices {
    hub: Hub,
    digest: u64,
    held: Vec<Held>,
    /// What the hub made of one event, reused so a pointer's move allocates nothing.
    out: Vec<InputEvent>,
    world: Lifetime,
    /// Where a contact the hub no longer holds is cancelled: the pointer last read
    /// in each view, in this world's lifetime.
    pointers: Vec<Pointer>,
    /// The world was restored or the rules installed, and the two are not yet
    /// reconciled.
    due: bool,
    seed: Option<Seed>,
}

impl Devices {
    fn seeded(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    /// Starts the hub over at `at`, the keyboard and the pointer joined, and tells
    /// it the controls `held`, admitting nothing unless `admit` (a seed).
    fn restart(&mut self, at: Tick, held: Vec<Held>, admit: bool) {
        self.hub = Hub::new(self.hub.bindings().clone());
        self.held = vec![Held::Bindings(self.digest)];
        self.connect(KEYS, Device::keyboard("keys"), Player(0), at);
        self.connect(MOUSE, Device::pointer("mouse"), Player(0), at);
        let as_read = self.seeded(Seed::ContactResumedAsRead);
        let one = self.seeded(Seed::PadsResumedOnePlayer);
        for held in held {
            let told = held.told(as_read);
            match held {
                Held::Bindings(_) => continue,
                Held::Pad(i, player) => {
                    let player = [player, Player(0)][usize::from(one)];
                    self.connect(pad(i), Device::gamepad("pad"), player, at);
                }
                Held::Contact(pointer) => self.read(pointer),
                _ => {}
            }
            self.held.push(held);
            if let Some((id, raw)) = told {
                let made = self.hub.raw(id, raw, at);
                self.out.extend(made.into_iter().filter(|_| admit));
            }
        }
    }

    /// Admits at `at`, once, what takes the world (`Sim::holding`) to what the hub
    /// holds: a release, an axis's value, a contact's cancel where the pointer was
    /// last read in its view. Nothing is pressed: what only the hub holds, it lets go of.
    fn reconcile(&mut self, world: Vec<InputEvent>, at: Tick) {
        let world = world.into_iter().filter(|e| e.at <= at);
        let mut all: Vec<_> = world.map(|e| (false, e)).collect();
        all.extend(self.hub.holding(at).into_iter().map(|e| (true, e)));
        exact_game_core::data::shared_sort_by(&mut all, |a, b| stream(&a.1).0.cmp(&stream(&b.1).0));
        use Seed::{ReconcilePresses as Presses, ReconcileSkipsAxes as Axes};
        let [presses, axes] = [Presses, Axes].map(|seed| self.seeded(seed));
        let contacts = self.seeded(Seed::ReconcileSkipsContacts);
        for events in all.chunk_by(|a, b| stream(&a.1).0 == stream(&b.1).0) {
            let last = |of_hub| events.iter().rev().find(|e| e.0 == of_hub);
            let value = |of_hub| last(of_hub).map_or([0.0; 2], |e| stream(&e.1).1);
            let (to, player) = (value(true), events[0].1.player);
            let kind = match &events[0].1.kind {
                _ if to.map(f32::to_bits) == value(false).map(f32::to_bits) => continue,
                K::Pressed(n) | K::Released(n) if to[0] == 0.0 => K::Released(n.clone()),
                K::Pressed(n) | K::Released(n) if presses => K::Pressed(n.clone()),
                K::Pressed(n) | K::Released(n) => {
                    self.hub.let_go(player, n);
                    continue;
                }
                K::Axis(n, _) if !axes => K::Axis(n.clone(), to),
                K::Pointer(p) if to[0] == 0.0 && !contacts => {
                    let read = self.pointers.iter().find(|read| read.view == p.view);
                    let mut cancel = *read.unwrap_or(p);
                    cancel.phase = Phase::Cancel;
                    K::Pointer(cancel)
                }
                K::Pointer(p) if to[0] != 0.0 => {
                    self.hub.let_go_contact(player, p.view);
                    continue;
                }
                _ => continue,
            };
            self.out.push(InputEvent { at, player, kind });
        }
        let (hub, as_read) = (&self.hub, self.seeded(Seed::ContactResumedAsRead));
        self.held
            .retain(|held| held.kept(hub) || (as_read && matches!(held, Held::Contact(_))));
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
        if let RawEvent::Pointer(pointer) = &raw {
            let foreign = self
                .held
                .iter()
                .any(|held| matches!(held, Held::Contact(owner) if owner.view != pointer.view));
            if foreign && !self.seeded(Seed::ForeignContact) {
                self.read(*pointer);
                return;
            }
        }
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
        self.read(*pointer);
        // A contact belongs to its view; the seed that lets another view's
        // event through lets it reach the contact too.
        let any = self.seeded(Seed::ForeignContact);
        let at = self
            .held
            .iter()
            .position(|h| matches!(h, Held::Contact(c) if any || c.view == pointer.view));
        let pressed = self.seeded(Seed::ContactKeepsPress);
        match (at, pointer.phase) {
            (None, Phase::Down) => self.held.push(Held::Contact(*pointer)),
            (Some(at), Phase::Up | Phase::Cancel) => drop(self.held.remove(at)),
            (Some(at), _) if !pressed => self.held[at] = Held::Contact(*pointer),
            _ => {}
        }
    }

    /// Keeps `pointer` as the last read in its view.
    fn read(&mut self, pointer: Pointer) {
        let one = self.seeded(Seed::OnePointer);
        self.pointers
            .retain(|read| !one && read.view != pointer.view);
        self.pointers.push(pointer);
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

/// Device rules under `bindings` for `sim`, holding nothing, and due to reconcile
/// `sim` with that: a world loaded before them may hold what no control does.
pub(crate) fn installed(bindings: Bindings, sim: &Sim) -> Box<dyn Any> {
    let mut rules = Devices {
        digest: data::digest(&bindings),
        hub: Hub::new(bindings),
        held: vec![],
        out: vec![],
        world: sim.lifetime().clone(),
        pointers: vec![],
        due: true,
        seed: None,
    };
    rules.restart(sim.tick(), vec![], false);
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

/// The world is due to be reconciled with the device rules, if they are installed.
pub(crate) fn due(s: &mut Session) {
    if s.sim.is_some() && s.devices.is_some() {
        if let Ok(rules) = s.rules() {
            rules.due = true;
        }
    }
}

/// Called after each rewind (`rewound`: the hub starts over from what the devices
/// hold now) and before each tick: reconciles the world if it is due.
pub(crate) fn restored(s: &mut Session, rewound: bool) -> Result<(), Refusal> {
    let (at, rules) = (s.stamp(), s.rules()?);
    if rewound {
        let forgets = rules.seeded(Seed::RewindForgetsHeld);
        let kept = |h: &Held| !forgets || matches!(h, Held::Pad(..));
        let held = std::mem::take(&mut rules.held);
        rules.restart(at, held.into_iter().filter(kept).collect(), false);
        rules.due = true;
    }
    s.admit()
}

/// The stream an input is of (a player's action, axis, or contact in a view) and
/// what it leaves there: an action or a contact 1 while held, an axis its value.
fn stream(event: &InputEvent) -> ((Player, u8, &str, u32), [f32; 2]) {
    let (p, held) = (event.player, |on: bool| [f32::from(u8::from(on)), 0.0]);
    let on = |c: &Pointer| !matches!(c.phase, Phase::Up | Phase::Cancel);
    match &event.kind {
        K::Pressed(n) => ((p, 0, n, 0), held(true)),
        K::Released(n) => ((p, 0, n, 0), held(false)),
        K::Axis(n, value) => ((p, 1, n, 0), *value),
        K::Pointer(c) => ((p, 2, "", c.view), held(on(c))),
        _ => ((p, 3, "", 0), held(false)),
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
    bindings_refused(error: exact_game_core::data::refusal::Fragment) = "E0183": "{error}";
    axis_twice(index: u32, axis: &'static str) = "E0185": "resume data holds gamepad {index}'s axis {axis} at two values; fix: keep its last value alone";
    axis_unheld(index: u32, axis: &'static str) = "E0186": "resume data holds gamepad {index}'s axis {axis} at zero or at no number; fix: list an axis only while it is away from zero";
    contacts_two() = "E0187": "resume data holds two contacts; fix: keep the last, since the rules keep one";
    named_late() = "E0188": "resume data names its bindings after what they held, or twice; fix: name them once, first";
}

fn hub_refused(error: HubError) -> Refusal {
    bindings_refused(error.into_fragment())
}

impl Session {
    /// The device rules, following the world first: a load starts them over with
    /// the pads joined, and the loaded world is due to be reconciled.
    fn rules(&mut self) -> Result<&mut Devices, Refusal> {
        let (at, seed) = (self.stamp(), self.seed);
        let sim = self.sim.as_ref().expect("checked ready");
        let rules = self.devices.as_mut().ok_or_else(no_devices)?;
        let rules: &mut Devices = rules.downcast_mut().expect("the session's devices");
        rules.seed = seed;
        if rules.world != *sim.lifetime() && !rules.seeded(Seed::LoadKeepsDevices) {
            rules.world = sim.lifetime().clone();
            rules.pointers.clear();
            rules.restart(at, rules.pads(), false);
            rules.due = true;
        }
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

    /// Admits what the hub made of an event, at the tick it was stamped with, and
    /// then, if the world is due, what reconciling it with the hub makes. While a tape
    /// supplies the world's inputs it admits nothing, and the world stays due.
    fn admit(&mut self) -> Result<(), Refusal> {
        if self.supplied && !self.seeded(Seed::SupplyReconciles) {
            self.rules()?.out.clear();
            return Ok(());
        }
        loop {
            let mut out = std::mem::take(&mut self.rules()?.out);
            for event in out.drain(..) {
                self.queue(event)?;
                self.nudged = true;
            }
            let (at, rules) = (self.stamp(), self.rules()?);
            rules.out = out;
            if !std::mem::take(&mut rules.due) {
                return Ok(());
            }
            let world = self.sim.as_ref().expect("checked ready").holding();
            self.rules()?.reconcile(world, at);
        }
    }

    /// Installs the device rules under `bindings`, the game's statement of them:
    /// from now on the session takes device events, and nothing is held, so what
    /// the world holds is reconciled with that by the next resume, device event or
    /// tick. A session none are installed on refuses every device event.
    pub fn devices(&mut self, bindings: Bindings) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let sim = s.sim.as_ref().expect("checked ready");
            s.devices = Some(installed(bindings, sim));
            s.restored = Some(restored);
            if s.seeded(Seed::HubScansAll) {
                s.rules()?.hub.inject_fault(HubFault::ScanAll);
            }
            s.rules()?.due &= !s.seeded(Seed::InstalledSettled);
            Ok(())
        })
    }

    /// Admits what a device event means under the bindings, stamped with the next
    /// tick. Refuses an event when no device rules are installed, a pad that joins
    /// twice, and an event of a pad not joined.
    pub fn device(&mut self, event: DeviceEvent) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            s.run_resume_before_input()?;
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

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn rebind_seeded_refusal(&mut self, bindings: Bindings) -> Result<(), Refusal> {
        self.rebind_with(bindings, true)
    }
    /// Replaces the bindings at the next tick, admitting there the releases of what
    /// they no longer bind as it was. Refuses bindings that overlap.
    pub fn rebind(&mut self, bindings: Bindings) -> Result<(), Refusal> {
        self.rebind_with(bindings, false)
    }
    fn rebind_with(&mut self, bindings: Bindings, _fault: bool) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            s.run_resume_before_input()?;
            let (at, rules) = (s.stamp(), s.rules()?);
            let released = rules.hub.rebind(bindings, at).map_err(|error| {
                #[cfg(debug_assertions)]
                if _fault {
                    use exact_game_core::data::refusal::Fragment;
                    let error = error.into_fragment();
                    return bindings_refused(Fragment::new(
                        format!("refused: {error}"),
                        error.data.code,
                        error.data.arguments,
                    ));
                }
                hub_refused(error)
            })?;
            rules.digest = data::digest(rules.hub.bindings());
            rules.held[0] = Held::Bindings(rules.digest);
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

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn settings_bindings(&self) -> Option<Bindings> {
        self.rules_ref().map(|rules| rules.hub.bindings().clone())
    }

    /// Starts the rules over, tells them the controls a save's resume data holds and
    /// reconciles the world with them: under the same bindings nothing is admitted.
    /// Data made under other bindings tells them nothing, so at the next tick what
    /// the world holds is released, its contact cancelled where the data has it
    /// and its axes zeroed. Refuses contradictory data before changing anything.
    pub fn resume(&mut self, held: Vec<Held>) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let late = s.seeded(Seed::ResumeChecksLate);
            if !late && !s.seeded(Seed::ResumeDataUnchecked) {
                data::check(&held)?;
            }
            let (at, rules) = (s.stamp(), s.rules()?);
            if late {
                data::check(&held)?;
            }
            let other = matches!(held.first(), Some(Held::Bindings(d)) if *d != rules.digest);
            if other && !rules.seeded(Seed::ResumeIgnoresBindings) {
                for held in &held {
                    if let Held::Contact(pointer) = held {
                        rules.read(*pointer);
                    }
                }
                rules.restart(at, rules.pads(), false);
            } else {
                let admits = rules.seeded(Seed::ResumeAdmits);
                rules.restart(at, held, admits);
            }
            rules.due = true;
            s.admit()
        })
    }
}
