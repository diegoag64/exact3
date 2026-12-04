//! Android `AMotionEvent` & `AKeyEvent` normalization with active-pointer-ID
//! tracking across `ACTION_POINTER_UP`, pre-admission move coalescing,
//! multi-hold capacity reservation, and derived focus tracking (LLP 1183.014 N6).

use crate::keys::android_keycode_to_physical;
use exact_game_core::PointerPhase;
use exact_game_host::{HostTime, MAX_INPUTS};

/// Raw Android motion action kinds matching `AMOTION_EVENT_ACTION_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidMotionAction {
    Down,
    Move,
    Up,
    Cancel,
    PointerDown { action_index: usize },
    PointerUp { action_index: usize },
}

/// One pointer sample in upright view pixels at a `CLOCK_MONOTONIC` nanosecond stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AndroidMotionSample {
    pub pointer_id: i32,
    pub x_px: f32,
    pub y_px: f32,
    pub timestamp_ns: u64,
}

/// One decoded `AMotionEvent` batch: historical samples oldest-first, then current pointers.
#[derive(Clone, Debug, PartialEq)]
pub struct AndroidTouchBatch {
    pub action: AndroidMotionAction,
    pub history: Vec<AndroidMotionSample>,
    pub current: Vec<AndroidMotionSample>,
}

/// Raw Android key event action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidKeyAction {
    Down,
    Up,
}

/// Normalized host event ready for `exact_game_mount::Handle::input` (`Posted::Device` / `Posted::Focus`).
#[derive(Clone, Debug, PartialEq)]
pub enum AndroidEvent {
    Pointer {
        at: HostTime,
        phase: PointerPhase,
        points: [f32; 2],
    },
    Key {
        at: HostTime,
        code: &'static str,
        down: bool,
    },
    Focus {
        at: HostTime,
        focused: bool,
    },
}

/// Pre-admission Android input adapter enforcing:
/// - primary pointer isolation via stable `active_pointer_id` (handling `ACTION_POINTER_UP` cleanly)
/// - oldest-first historical move emission
/// - pre-admission move coalescing (never crossing Down/Up/Cancel/Key/Focus boundaries)
/// - multi-hold capacity reservation (`pending.len() + active_holds + 2 <= MAX_INPUTS`)
/// - derived focus `resumed && window_focused` reconciled against `game/mount::Handle`'s initial state
#[derive(Clone, Debug)]
pub struct AndroidInputAdapter {
    density: f32,
    active_pointer_id: Option<i32>,
    held_keys: Vec<i32>,
    resumed: bool,
    window_focused: bool,
    derived_focused: bool,
    pending: Vec<AndroidEvent>,
    pub dropped_downs: u64,
}

impl AndroidInputAdapter {
    /// Creates an adapter synchronized with `game/mount::Handle`'s initial `focused = true`
    /// state (reconciling startup `onResume`/`onWindowFocusChanged` order cleanly).
    pub fn new(density: f32) -> Self {
        Self {
            density: if density.is_finite() && density > 0.0 {
                density
            } else {
                1.0
            },
            active_pointer_id: None,
            held_keys: Vec::new(),
            resumed: true,
            window_focused: true,
            derived_focused: true,
            pending: Vec::new(),
            dropped_downs: 0,
        }
    }

    pub fn set_density(&mut self, density: f32) {
        if density.is_finite() && density > 0.0 {
            self.density = density;
        }
    }

    pub fn active_pointer_id(&self) -> Option<i32> {
        self.active_pointer_id
    }

    pub fn active_holds(&self) -> usize {
        usize::from(self.active_pointer_id.is_some()) + self.held_keys.len()
    }

    pub fn derived_focused(&self) -> bool {
        self.derived_focused
    }

    pub fn drain(&mut self) -> Vec<AndroidEvent> {
        std::mem::take(&mut self.pending)
    }

    fn has_room_for_new_hold(&self) -> bool {
        // Reserve 1 slot for this Down + 1 slot for its future Up/Cancel + 1 per existing hold.
        self.pending.len() + self.active_holds() + 2 <= MAX_INPUTS
    }

    fn push_pointer(&mut self, phase: PointerPhase, sample: AndroidMotionSample) {
        let points = [sample.x_px / self.density, sample.y_px / self.density];
        let at = HostTime(sample.timestamp_ns);
        if phase == PointerPhase::Move {
            // Pre-admission move coalescing ONLY when the tail is also a Move (never across boundaries).
            if let Some(AndroidEvent::Pointer {
                phase: PointerPhase::Move,
                at: tail_at,
                points: tail_pts,
            }) = self.pending.last_mut()
            {
                *tail_at = at;
                *tail_pts = points;
                return;
            }
            if self.pending.len() + self.active_holds() >= MAX_INPUTS {
                return;
            }
        }
        self.pending
            .push(AndroidEvent::Pointer { at, phase, points });
    }

    /// Processes one `AMotionEvent` batch strictly following `LLP 1183.014` N6.
    pub fn on_touch_batch(&mut self, batch: &AndroidTouchBatch) {
        match batch.action {
            AndroidMotionAction::Down => {
                if self.active_pointer_id.is_some() {
                    return;
                }
                let Some(&sample) = batch.current.first() else {
                    return;
                };
                if !self.has_room_for_new_hold() {
                    self.dropped_downs += 1;
                    return;
                }
                self.active_pointer_id = Some(sample.pointer_id);
                self.push_pointer(PointerPhase::Down, sample);
            }
            AndroidMotionAction::PointerDown { .. } => {
                // Secondary finger ignored, never merged into the primary pointer.
            }
            AndroidMotionAction::Move => {
                let Some(active_id) = self.active_pointer_id else {
                    return;
                };
                for &sample in &batch.history {
                    if sample.pointer_id == active_id {
                        self.push_pointer(PointerPhase::Move, sample);
                    }
                }
                if let Some(&sample) = batch.current.iter().find(|s| s.pointer_id == active_id) {
                    self.push_pointer(PointerPhase::Move, sample);
                }
            }
            AndroidMotionAction::PointerUp { action_index } => {
                let Some(active_id) = self.active_pointer_id else {
                    return;
                };
                if let Some(&sample) = batch.current.get(action_index) {
                    if sample.pointer_id == active_id {
                        self.active_pointer_id = None;
                        self.push_pointer(PointerPhase::Up, sample);
                    }
                }
            }
            AndroidMotionAction::Up => {
                let Some(active_id) = self.active_pointer_id.take() else {
                    return;
                };
                if let Some(&sample) = batch
                    .current
                    .iter()
                    .find(|s| s.pointer_id == active_id)
                    .or_else(|| batch.current.first())
                {
                    self.push_pointer(PointerPhase::Up, sample);
                }
            }
            AndroidMotionAction::Cancel => {
                let Some(active_id) = self.active_pointer_id.take() else {
                    return;
                };
                if let Some(&sample) = batch
                    .current
                    .iter()
                    .find(|s| s.pointer_id == active_id)
                    .or_else(|| batch.current.first())
                {
                    self.push_pointer(PointerPhase::Cancel, sample);
                }
            }
        }
    }

    /// Processes one hardware `AKeyEvent` with multi-hold reservation.
    pub fn on_key_event(&mut self, keycode: i32, action: AndroidKeyAction, timestamp_ns: u64) {
        let Some(code) = android_keycode_to_physical(keycode) else {
            return;
        };
        let at = HostTime(timestamp_ns);
        match action {
            AndroidKeyAction::Down => {
                if self.held_keys.contains(&keycode) {
                    return;
                }
                if !self.has_room_for_new_hold() {
                    self.dropped_downs += 1;
                    return;
                }
                self.held_keys.push(keycode);
                self.pending.push(AndroidEvent::Key {
                    at,
                    code,
                    down: true,
                });
            }
            AndroidKeyAction::Up => {
                if let Some(pos) = self.held_keys.iter().position(|&k| k == keycode) {
                    self.held_keys.remove(pos);
                    self.pending.push(AndroidEvent::Key {
                        at,
                        code,
                        down: false,
                    });
                }
            }
        }
    }

    /// Updates `resumed` or `window_focused` and emits one stamped `Focus`
    /// transition whenever `resumed && window_focused` changes. Focus loss uses
    /// the reserved slot (never dropped) and clears active hold tracking.
    pub fn set_resumed(&mut self, resumed: bool, timestamp_ns: u64) {
        self.resumed = resumed;
        self.sync_focus(timestamp_ns);
    }

    pub fn set_window_focused(&mut self, focused: bool, timestamp_ns: u64) {
        self.window_focused = focused;
        self.sync_focus(timestamp_ns);
    }

    fn sync_focus(&mut self, timestamp_ns: u64) {
        let next = self.resumed && self.window_focused;
        if next != self.derived_focused {
            self.derived_focused = next;
            if !next {
                self.active_pointer_id = None;
                self.held_keys.clear();
            }
            self.pending.push(AndroidEvent::Focus {
                at: HostTime(timestamp_ns),
                focused: next,
            });
        }
    }
}
