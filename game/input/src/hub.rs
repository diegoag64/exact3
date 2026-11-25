//! Host-side input hub: connections, player assignments, ordered lifecycle
//! changes, raw event translation, axis shaping/quantization and prompt lookup.
use crate::bindings::{AxisConfig, BindingError, Bindings, EntryKind};
use crate::control::{
    AxisSource, ConnectionId, Control, Device, DeviceKind, GamepadAxis, Prompt, RawEvent,
};
use exact_game_core::data::{OrderedMap, OrderedSet, SortedMap};
use exact_game_core::math::{round, sqrt};
use exact_game_core::{InputEvent, InputKind, Player, Pointer, PointerPhase, Tick};
use std::{cmp::Reverse, fmt};
/// The quantization step applied to every emitted axis component (`1 / 256`).
pub const AXIS_STEP: f32 = 1.0 / 256.0;
/// Quantizes an axis component to [`AXIS_STEP`] using software rounding.
pub fn quantize(v: f32) -> f32 {
    quantize_checked(v, true)
}
pub(crate) fn quantize_checked(v: f32, guard: bool) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    if guard && v.abs() >= 65536.0 {
        return v;
    }
    round(v * 256.0) / 256.0 + 0.0
}
/// Why a hub lifecycle call was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubError {
    DuplicateConnection(ConnectionId),
    UnknownConnection(ConnectionId),
    OutOfOrder(Tick, Tick),
    Bindings(BindingError),
}

impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateConnection(id) => write!(
                f,
                "connection {} already joined; leave it before joining again",
                id.0
            ),
            Self::UnknownConnection(id) => {
                write!(f, "connection {} is not joined; join it first", id.0)
            }
            Self::OutOfOrder(at, last) => write!(
                f,
                "hub tick {} precedes {}; use a tick at or after {}",
                at.0, last.0, last.0
            ),
            Self::Bindings(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for HubError {}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubFault {
    LeakToOtherPlayer,
    SwapKeepsHeld,
    LostDropsReleases,
    LostDoubleRelease,
    SkipQuantize,
    SkipDeadZone,
    TagActionWithDevice,
    AcceptPast,
    RefusalMovesClock,
    RebindAll,
    WrongStep,
    ScanAll,
    RebindKeepsKind,
    ShareContact,
}

type AxisMap = Vec<(GamepadAxis, f32)>;
type AxisVals = Vec<(String, [f32; 2])>;
type Target = OrderedSet<(Reverse<u32>, usize)>;

#[derive(Clone, Debug)]
struct Conn(
    ConnectionId,
    Device,
    Option<Player>,
    Vec<(Control, bool)>,
    AxisMap,
);

impl Conn {
    fn down(&self, c: &Control) -> bool {
        self.3.iter().any(|(x, on)| x == c && *on)
    }
    fn axis(&self, a: GamepadAxis) -> f32 {
        self.4.iter().find(|(k, _)| *k == a).map_or(0.0, |x| x.1)
    }
    fn release_all(&mut self) {
        self.3.iter_mut().for_each(|x| x.1 = false);
        self.4.clear();
    }
}

#[derive(Clone, Debug)]
struct PlayerState(Vec<String>, AxisVals, Option<DeviceKind>);

/// Host-side bridge from raw device connections to player-scoped `InputEvent`s.
/// Each player/view has one logical pointer from down through up or cancel.
/// Competing contacts are suppressed until they end, even after the owner ends.
/// Simultaneous pointers require future logical slots; device ids never enter a world.
#[derive(Default)]
pub struct Hub {
    bindings: Bindings,
    conns: Vec<Conn>,
    players: SortedMap<Player, PlayerState>,
    contacts: SortedMap<(ConnectionId, u32), (Player, Pointer, bool)>,
    last_tick: Option<Tick>,
    #[cfg(debug_assertions)]
    fault: Option<HubFault>,
    index: OrderedMap<(Player, String), Vec<usize>>,
    targets: OrderedMap<(Player, String), Target>,
    values: Vec<[f32; 2]>,
    #[cfg(debug_assertions)]
    visits: std::cell::Cell<usize>,
}

fn clone_sorted<K: Copy + Ord, V: Clone>(m: &SortedMap<K, V>) -> SortedMap<K, V> {
    let mut out = SortedMap::new();
    for (&k, v) in m.iter() {
        out.insert(k, v.clone());
    }
    out
}

impl Clone for Hub {
    fn clone(&self) -> Self {
        let mut index = OrderedMap::new();
        for (k, v) in self.index.iter() {
            index.insert(k.clone(), v.clone());
        }
        let mut targets = OrderedMap::new();
        for (k, v) in self.targets.iter() {
            let mut set = Target::new();
            for &e in v.iter() {
                set.insert(e);
            }
            targets.insert(k.clone(), set);
        }
        Self {
            bindings: self.bindings.clone(),
            conns: self.conns.clone(),
            players: clone_sorted(&self.players),
            contacts: clone_sorted(&self.contacts),
            last_tick: self.last_tick,
            #[cfg(debug_assertions)]
            fault: self.fault,
            index,
            targets,
            values: self.values.clone(),
            #[cfg(debug_assertions)]
            visits: std::cell::Cell::new(self.visits.get()),
        }
    }
}

impl fmt::Debug for Hub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hub")
            .field("bindings", &self.bindings)
            .field("conns", &self.conns)
            .field("last_tick", &self.last_tick)
            .finish_non_exhaustive()
    }
}

impl Hub {
    pub fn new(bindings: Bindings) -> Self {
        let mut hub = Self {
            bindings,
            ..Default::default()
        };
        hub.index();
        hub
    }
    fn index(&mut self) {
        self.index.clear();
        self.targets.clear();
        self.values = vec![[0.0; 2]; self.bindings.entries.len()];
        for (i, e) in self.bindings.entries.iter().enumerate() {
            for ch in e.2.channels() {
                let key = (e.0, ch);
                if let Some(list) = self.index.get_mut(&key) {
                    list.push(i);
                } else {
                    self.index.insert(key, vec![i]);
                }
            }
            let key = (e.0, e.1.clone());
            if !self.targets.contains_key(&key) {
                self.targets.insert(key, Target::new());
            }
        }
    }
    #[cfg(debug_assertions)]
    pub fn binding_visits(&self) -> usize {
        self.visits.get()
    }
    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }
    pub fn player_of(&self, id: ConnectionId) -> Option<Player> {
        self.conns.iter().find(|c| c.0 == id)?.2
    }
    #[doc(hidden)]
    pub fn inject_fault(&mut self, _fault: HubFault) {
        #[cfg(debug_assertions)]
        {
            self.fault = Some(_fault);
        }
    }
    fn has_fault(&self, _fault: HubFault) -> bool {
        #[cfg(debug_assertions)]
        return self.fault == Some(_fault);
        #[cfg(not(debug_assertions))]
        false
    }
    fn order(&mut self, at: Tick) -> Result<(), HubError> {
        if let Some(last) = self
            .last_tick
            .filter(|l| at < *l && !self.has_fault(HubFault::AcceptPast))
        {
            return Err(HubError::OutOfOrder(at, last));
        }
        if self.has_fault(HubFault::RefusalMovesClock) {
            self.last_tick = Some(at);
        }
        Ok(())
    }
    fn conn_idx(&self, id: ConnectionId) -> Result<usize, HubError> {
        let i = self.conns.iter().position(|c| c.0 == id);
        i.ok_or(HubError::UnknownConnection(id))
    }
    fn state_mut(&mut self, player: Player) -> &mut PlayerState {
        if !self.players.contains_key(&player) {
            self.players
                .insert(player, PlayerState(vec![], vec![], None));
        }
        self.players.get_mut(&player).expect("inserted player")
    }
    /// Joins a connection at `at` and assigns it to `player` or to none.
    pub fn join(
        &mut self,
        id: ConnectionId,
        device: Device,
        player: Option<Player>,
        at: Tick,
    ) -> Result<(), HubError> {
        self.order(at)?;
        if self.conns.iter().any(|c| c.0 == id) {
            return Err(HubError::DuplicateConnection(id));
        }
        self.last_tick = Some(at);
        let kind = device.kind;
        self.conns.push(Conn(id, device, player, vec![], vec![]));
        if let Some(p) = player {
            self.state_mut(p).2 = Some(kind);
        }
        Ok(())
    }
    /// Reassigns a connection to another player (or none) at `at`, releasing what it held.
    pub fn reassign(
        &mut self,
        id: ConnectionId,
        player: Option<Player>,
        at: Tick,
    ) -> Result<Vec<InputEvent>, HubError> {
        self.order(at)?;
        let idx = self.conn_idx(id)?;
        self.last_tick = Some(at);
        let (old, kind) = (self.conns[idx].2, self.conns[idx].1.kind);
        let skip = self.has_fault(HubFault::SwapKeepsHeld);
        if !skip {
            self.conns[idx].release_all();
        }
        self.conns[idx].2 = player;
        if let Some(p) = player {
            self.state_mut(p).2 = Some(kind);
        }
        if skip {
            return Ok(vec![]);
        }
        let mut out = self.end_contacts(id, at);
        out.extend(old.map_or_else(Vec::new, |p| self.sync(p, at)));
        Ok(out)
    }
    /// Removes a connection at `at` and releases everything it held.
    pub fn leave(&mut self, id: ConnectionId, at: Tick) -> Result<Vec<InputEvent>, HubError> {
        self.order(at)?;
        let idx = self.conn_idx(id)?;
        self.last_tick = Some(at);
        let p = self.conns.remove(idx).2;
        let mut out = self.end_contacts(id, at);
        out.extend(p.map_or_else(Vec::new, |p| self.sync(p, at)));
        Ok(out)
    }
    /// Replaces the bindings table at `at`, releasing actions whose bindings changed.
    pub fn rebind(&mut self, bindings: Bindings, at: Tick) -> Result<Vec<InputEvent>, HubError> {
        self.order(at)?;
        bindings.validate().map_err(HubError::Bindings)?;
        self.last_tick = Some(at);
        let rebind_all = self.has_fault(HubFault::RebindAll);
        if self.bindings == bindings && !rebind_all {
            return Ok(vec![]);
        }
        for c in &mut self.conns {
            let changed = |channel: &str| {
                rebind_all
                    || self
                        .bindings
                        .entries
                        .iter()
                        .chain(&bindings.entries)
                        .any(|e| {
                            Some(e.0) == c.2
                                && e.2.channels().iter().any(|s| s == channel)
                                && !(self.bindings.entries.contains(e)
                                    && bindings.entries.contains(e))
                        })
            };
            for (ctrl, on) in &mut c.3 {
                if changed(ctrl.channel()) {
                    *on = false;
                }
            }
            c.4.retain(|(axis, _)| !changed(axis.as_str()));
        }
        let mut out = Vec::new();
        if !self.has_fault(HubFault::RebindKeepsKind) {
            self.players.retain(|&player, st| {
                let keeps = |name: &str, action| {
                    bindings.entries.iter().any(|e| {
                        e.0 == player
                            && e.1 == name
                            && matches!(e.2, EntryKind::Action(_)) == action
                    })
                };
                st.0.retain(|n| {
                    if keeps(n, true) {
                        return true;
                    }
                    out.push(InputEvent {
                        at,
                        player,
                        kind: InputKind::Released(n.clone()),
                    });
                    false
                });
                st.1.retain(|(n, _)| {
                    if keeps(n, false) {
                        return true;
                    }
                    out.push(InputEvent {
                        at,
                        player,
                        kind: InputKind::Axis(n.clone(), [0.0; 2]),
                    });
                    false
                });
                true
            });
        }
        self.bindings = bindings;
        self.index();
        let ps: Vec<_> = self.players.keys().copied().collect();
        out.extend(ps.into_iter().flat_map(|p| self.sync(p, at)));
        Ok(out)
    }
    /// Translates a raw event; panics on a stale tick before changing state.
    pub fn raw(&mut self, id: ConnectionId, event: RawEvent, at: Tick) -> Vec<InputEvent> {
        let mut out = vec![];
        self.raw_into(id, event, at, &mut out);
        out
    }
    /// Translates a raw event as [`Hub::raw`] does, appending what it makes to
    /// `out`: a pointer's move allocates nothing once `out` has room.
    pub fn raw_into(
        &mut self,
        id: ConnectionId,
        event: RawEvent,
        at: Tick,
        out: &mut Vec<InputEvent>,
    ) {
        use {Control as C, DeviceKind as K, RawEvent as R};
        if let Err(HubError::OutOfOrder(at, last)) = self.order(at) {
            crate::refusal::raw_out_of_order(at.0, last.0);
        }
        let Ok(idx) = self.conn_idx(id) else {
            return;
        };
        self.last_tick = Some(at);
        let (kind, player) = (self.conns[idx].1.kind, self.conns[idx].2);
        if let (K::Pointer, R::Pointer(ptr)) = (kind, &event) {
            let Some(player) = player else { return };
            self.state_mut(player).2 = Some(kind);
            return self.contact(id, player, *ptr, at, out);
        }
        let channel = match &event {
            R::Key { code, .. } => code.clone(),
            R::GamepadButton { button, .. } => C::GamepadButton(*button).channel().into(),
            R::GamepadAxis { axis, .. } => axis.as_str().into(),
            R::PointerButton { button, .. } => button.as_str().into(),
            R::Pointer(_) => String::new(),
        };
        let c = &mut self.conns[idx];
        let ctrl = match (kind, event) {
            (K::Keyboard, R::Key { code, down }) => Some((C::Key(code), down)),
            (K::Gamepad, R::GamepadButton { button: b, down }) => Some((C::GamepadButton(b), down)),
            (K::Pointer, R::PointerButton { button: b, down }) => Some((C::PointerButton(b), down)),
            (K::Gamepad, R::GamepadAxis { axis, value }) => {
                let v = match value {
                    x if x.is_finite() => clamp_f32(x, -1.0, 1.0),
                    _ => 0.0,
                };
                match c.4.iter_mut().find(|(a, _)| *a == axis) {
                    Some(s) => s.1 = v,
                    None => c.4.push((axis, v)),
                }
                None
            }
            _ => return,
        };
        if let Some((x, down)) = ctrl {
            if !down {
                c.3.retain(|(k, _)| k != &x);
            } else if !c.3.iter().any(|(k, _)| k == &x) {
                c.3.push((x, true));
            }
        }
        let Some(player) = player else { return };
        self.state_mut(player).2 = Some(kind);
        let ids = self
            .index
            .get(&(player, channel))
            .cloned()
            .unwrap_or_default();
        #[cfg_attr(not(debug_assertions), allow(unused_mut))]
        let mut made = self.sync_ids(player, at, &ids);
        #[cfg(debug_assertions)]
        if self.has_fault(HubFault::TagActionWithDevice) {
            for e in &mut made {
                if let InputKind::Pressed(n) = &mut e.kind {
                    *n = format!("{}:{n}", self.conns[idx].1.name);
                }
            }
        }
        #[cfg(debug_assertions)]
        self.dup_fault(&mut made, HubFault::LeakToOtherPlayer);
        out.extend(made);
    }
    /// Whether connection `id` holds `control` down, as the hub last read it.
    pub fn down(&self, id: ConnectionId, control: &Control) -> bool {
        self.conns.iter().any(|c| c.0 == id && c.down(control))
    }
    /// Connection `id`'s `axis`, as the hub last read it: zero when it has none.
    pub fn axis(&self, id: ConnectionId, axis: GamepadAxis) -> f32 {
        let conn = self.conns.iter().find(|c| c.0 == id);
        conn.map_or(0.0, |c| c.axis(axis))
    }
    /// What the hub holds, as the events that make it, stamped `at`: each player's
    /// actions down (`Pressed`) and axes away from zero (`Axis`), then each contact
    /// whose events it admits (`Pointer`, as last read).
    pub fn holding(&self, at: Tick) -> Vec<InputEvent> {
        let mut out = vec![];
        let mut push = |player, kind| out.push(InputEvent { at, player, kind });
        for (&player, PlayerState(actions, axes, _)) in self.players.iter() {
            for action in actions {
                push(player, InputKind::Pressed(action.clone()));
            }
            for (name, value) in axes {
                push(player, InputKind::Axis(name.clone(), *value));
            }
        }
        for &(player, pointer, owned) in self.contacts.values() {
            if owned {
                push(player, InputKind::Pointer(pointer));
            }
        }
        out
    }
    /// Lets go of `player`'s action `name` with no event, as a rebinding lets go of
    /// what it changes: each control bound to it reads as up until it is released
    /// and pressed again. For a host whose world does not hold what the hub does.
    pub fn let_go(&mut self, player: Player, name: &str) {
        let entries = &self.bindings.entries;
        let target = |e: &&crate::bindings::Entry| e.0 == player && e.1 == name;
        let channels: Vec<String> = entries
            .iter()
            .filter(target)
            .flat_map(|e| e.2.channels())
            .collect();
        for conn in self.conns.iter_mut().filter(|c| c.2 == Some(player)) {
            for (control, on) in &mut conn.3 {
                *on &= !channels.iter().any(|c| c == control.channel());
            }
        }
        drop(self.sync(player, self.last_tick.unwrap_or_default()));
    }
    /// Releases a lost connection once; panics on a stale tick before changing state.
    pub fn lost(&mut self, id: ConnectionId, at: Tick) -> Vec<InputEvent> {
        if let Err(HubError::OutOfOrder(at, last)) = self.order(at) {
            crate::refusal::lost_out_of_order(at.0, last.0);
        }
        let Ok(idx) = self.conn_idx(id) else {
            return vec![];
        };
        self.last_tick = Some(at);
        let p = self.conns.remove(idx).2;
        let mut out = self.end_contacts(id, at);
        let Some(p) = p else { return out };
        if self.has_fault(HubFault::LostDropsReleases) {
            return vec![];
        }
        out.extend(self.sync(p, at));
        #[cfg(debug_assertions)]
        self.dup_fault(&mut out, HubFault::LostDoubleRelease);
        out
    }
    fn contact(
        &mut self,
        id: ConnectionId,
        player: Player,
        ptr: Pointer,
        at: Tick,
        out: &mut Vec<InputEvent>,
    ) {
        let key = (id, ptr.view);
        if ptr.phase == PointerPhase::Down && !self.contacts.contains_key(&key) {
            let owned = self.has_fault(HubFault::ShareContact)
                || !self
                    .contacts
                    .values()
                    .any(|(p, pointer, owned)| *p == player && pointer.view == ptr.view && *owned);
            self.contacts.insert(key, (player, ptr, owned));
        }
        let Some((player, last, owned)) = self.contacts.get_mut(&key) else {
            return;
        };
        *last = ptr;
        if *owned {
            let (player, kind) = (*player, InputKind::Pointer(ptr));
            out.push(InputEvent { at, player, kind });
        }
        if matches!(ptr.phase, PointerPhase::Up | PointerPhase::Cancel) {
            self.contacts.remove(&key);
        }
    }
    fn end_contacts(&mut self, id: ConnectionId, at: Tick) -> Vec<InputEvent> {
        let mut out = Vec::new();
        self.contacts
            .retain(|(connection, _), (player, pointer, owned)| {
                if *connection != id {
                    return true;
                }
                if *owned {
                    pointer.phase = PointerPhase::Cancel;
                    out.push(InputEvent {
                        at,
                        player: *player,
                        kind: InputKind::Pointer(*pointer),
                    });
                }
                false
            });
        out
    }
    #[cfg(debug_assertions)]
    fn dup_fault(&self, out: &mut Vec<InputEvent>, want: HubFault) {
        if self.fault != Some(want) {
            return;
        }
        let leak = want == HubFault::LeakToOtherPlayer;
        for i in 0..out.len() {
            let hit = matches!(out[i].kind, InputKind::Pressed(_) if leak)
                || matches!(out[i].kind, InputKind::Released(_) if !leak);
            if hit {
                let mut e = out[i].clone();
                e.player = Player(e.player.0.wrapping_add(u8::from(leak)));
                out.push(e);
            }
        }
    }
    /// The physical control and device kind bound to `action` (or axis) for `player`.
    pub fn prompt(&self, player: Player, action: &str) -> Option<Prompt> {
        let connected = |kind| {
            self.conns
                .iter()
                .any(|c| c.2 == Some(player) && c.1.kind == kind)
        };
        let last = self
            .players
            .get(&player)
            .and_then(|s| s.2)
            .filter(|k| connected(*k));
        let e = self
            .bindings
            .entries
            .iter()
            .filter(|e| e.0 == player && e.1 == action)
            .min_by_key(|e| {
                (
                    Some(e.2.device_kind()) != last,
                    !connected(e.2.device_kind()),
                )
            })?;
        Some(Prompt {
            kind: e.2.device_kind(),
            control: e.2.label(),
        })
    }
    fn sync(&mut self, player: Player, at: Tick) -> Vec<InputEvent> {
        let entries = &self.bindings.entries;
        let ids: Vec<_> = (0..entries.len())
            .filter(|&i| entries[i].0 == player)
            .collect();
        self.sync_ids(player, at, &ids)
    }
    fn sync_ids(&mut self, player: Player, at: Tick, ids: &[usize]) -> Vec<InputEvent> {
        #[cfg(debug_assertions)]
        if self.fault == Some(HubFault::ScanAll) {
            for _ in &self.bindings.entries {
                self.visits.set(self.visits.get() + 1);
            }
        }
        let mut names = OrderedMap::new();
        for &i in ids {
            #[cfg(debug_assertions)]
            self.visits.set(self.visits.get() + 1);
            let e = &self.bindings.entries[i];
            let value = self.value(player, &e.2);
            let target = self
                .targets
                .get_mut(&(player, e.1.clone()))
                .expect("indexed target");
            target.remove(&(Reverse(magnitude(self.values[i])), i));
            target.insert((Reverse(magnitude(value)), i));
            self.values[i] = value;
            names.insert(e.1.clone(), matches!(e.2, EntryKind::Action(_)));
        }
        let mut out = vec![];
        for (name, &action) in names.iter() {
            let val = self
                .targets
                .get(&(player, name.clone()))
                .and_then(|v| v.iter().next())
                .map_or([0.0; 2], |(_, i)| self.values[*i]);
            let st = self.state_mut(player);
            let kind = if action {
                let was = st.0.contains(name);
                let now = val[0] != 0.0;
                if was == now {
                    continue;
                }
                if now {
                    st.0.push(name.clone());
                    InputKind::Pressed(name.clone())
                } else {
                    st.0.retain(|n| n != name);
                    InputKind::Released(name.clone())
                }
            } else {
                let prev =
                    st.1.iter()
                        .find(|(n, _)| n == name)
                        .map_or([0.0; 2], |x| x.1);
                if [prev[0].to_bits(), prev[1].to_bits()] == [val[0].to_bits(), val[1].to_bits()] {
                    continue;
                }
                st.1.retain(|(n, _)| n != name);
                if val != [0.0; 2] {
                    st.1.push((name.clone(), val));
                }
                InputKind::Axis(name.clone(), val)
            };
            out.push(InputEvent { at, player, kind });
        }
        out
    }
    fn value(&self, player: Player, kind: &EntryKind) -> [f32; 2] {
        let (no_dz, p) = (self.has_fault(HubFault::SkipDeadZone), Some(player));
        let (mut best, mut best_sq) = ([0.0f32; 2], 0.0f32);
        let mut pick = |x: f32, y: f32, cfg: AxisConfig| {
            let dz = cfg.dead_zone * f32::from(!no_dz);
            let m = sqrt(x * x + y * y);
            if m <= dz || m == 0.0 {
                return;
            }
            let f = ((m.min(1.0) - dz) / (1.0 - dz) / m) * cfg.scale;
            let (vx, vy) = (x * f, y * f);
            let sq = vx * vx + vy * vy;
            if sq > best_sq {
                (best, best_sq) = ([vx, vy], sq);
            }
        };
        match kind {
            EntryKind::Axis(src, cfg) => {
                for c in &self.conns {
                    if c.2 == p && c.1.kind == DeviceKind::Gamepad {
                        let (x, y) = raw_gamepad(c, *src);
                        pick(x, y, *cfg);
                    }
                }
            }
            EntryKind::Composite(k, cfg) => {
                let dn = |i: usize| {
                    let c = Control::Key(k[i].clone());
                    self.conns.iter().any(|x| x.2 == p && x.down(&c)) as i32
                };
                pick((dn(3) - dn(2)) as f32, (dn(0) - dn(1)) as f32, *cfg);
            }
            EntryKind::Action(ctrl) => {
                return [
                    f32::from(self.conns.iter().any(|c| c.2 == p && c.down(ctrl))),
                    0.0,
                ]
            }
        }
        #[cfg(debug_assertions)]
        match self.fault {
            Some(HubFault::SkipQuantize) => return best,
            Some(HubFault::WrongStep) => {
                return [
                    round(best[0] * 128.0) / 128.0,
                    round(best[1] * 128.0) / 128.0,
                ]
            }
            _ => {}
        }
        [quantize(best[0]), quantize(best[1])]
    }
}

use exact_game_core::data::refusal::clamp_f32;

fn raw_gamepad(c: &Conn, src: AxisSource) -> (f32, f32) {
    use GamepadAxis as G;
    let c01 = |a| clamp_f32(c.axis(a), 0.0, 1.0);
    match src.axes() {
        [G::LeftTrigger, G::RightTrigger] => (c01(G::RightTrigger) - c01(G::LeftTrigger), 0.0),
        [a @ (G::LeftTrigger | G::RightTrigger)] => (c01(*a), 0.0),
        [a, b] => (c.axis(*a), c.axis(*b)),
        [a] => (c.axis(*a), 0.0),
        _ => (0.0, 0.0),
    }
}

fn magnitude(v: [f32; 2]) -> u32 {
    (v[0] * v[0] + v[1] * v[1]).to_bits()
}
