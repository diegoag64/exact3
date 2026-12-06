//! Session-scoped native host adapter for `@exact/keyboard`
//! (LLP 1172.008 E2/E3/E7/E12, LLP 1209.003 D1).
//!
//! Bridges display-frame coalesced keyboard metrics, accessory bar items, and `dismiss`
//! through `ModuleDoor` with zero global mutable state (P12) and deterministic `destroy()`.
#![forbid(unsafe_code)]

use crate::{KeyboardCurve, KeyboardMetrics, KeyboardSession, PACKAGE_ID};
use exact_module_door::lease::{Admission, HostCoordinatorRegistry, LeaseId};
use exact_module_door::streams::HostClockMode;
use exact_module_door::{CallOrigin, DoorError, ModuleDoor};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, VecDeque};

/// Thin host keyboard edge injected into `KeyboardNativeHost`.
pub trait KeyboardEdge: Send {
    fn dismiss_keyboard(&mut self, now_ms: u64) -> Result<(), String>;
    fn push_metrics(&mut self, now_ms: u64, metrics: KeyboardMetrics) -> bool;
    fn drain_on_frame(&mut self) -> Option<KeyboardMetrics>;
    fn set_accessory_items(&mut self, items: Vec<String>) -> bool;
    fn accessory_items(&self) -> &[String];
    fn destroy(&mut self);
    fn is_destroyed(&self) -> bool;
}

/// Real Rust host edge wrapping `KeyboardSession` with zero global mutable state (P12).
pub struct RealKeyboardEdge {
    session: KeyboardSession,
    destroyed: bool,
    dismiss_count: u64,
}

impl RealKeyboardEdge {
    pub fn new(mode: HostClockMode) -> Self {
        Self {
            session: KeyboardSession::new(mode),
            destroyed: false,
            dismiss_count: 0,
        }
    }

    pub fn dismiss_count(&self) -> u64 {
        self.dismiss_count
    }
}

impl KeyboardEdge for RealKeyboardEdge {
    fn dismiss_keyboard(&mut self, now_ms: u64) -> Result<(), String> {
        if self.destroyed {
            return Err("SESSION_DESTROYED".into());
        }
        self.dismiss_count += 1;
        self.session.push_metrics(
            now_ms,
            KeyboardMetrics {
                visible: false,
                height_px: 0,
                duration_ms: 0,
                curve: KeyboardCurve::Linear,
                focused_field_id: None,
            },
        );
        Ok(())
    }

    fn push_metrics(&mut self, now_ms: u64, metrics: KeyboardMetrics) -> bool {
        if self.destroyed {
            return false;
        }
        self.session.push_metrics(now_ms, metrics)
    }

    fn drain_on_frame(&mut self) -> Option<KeyboardMetrics> {
        self.session.drain_on_frame()
    }

    fn set_accessory_items(&mut self, items: Vec<String>) -> bool {
        if self.destroyed {
            return false;
        }
        self.session.set_accessory_items(items)
    }

    fn accessory_items(&self) -> &[String] {
        self.session.accessory_items()
    }

    fn destroy(&mut self) {
        self.destroyed = true;
        self.session.destroy();
    }

    fn is_destroyed(&self) -> bool {
        self.destroyed
    }
}

/// A host call's outcome: its reply, or the request still pending in the door
/// (queued behind a held resource, or awaiting a host event).
#[derive(Clone, Debug, PartialEq)]
pub enum HostReply {
    Done(Json),
    Pending { request_id: u64 },
}

/// An operation the door queued, run by `resume` once its lease is granted.
enum QueuedOp {
    Dismiss,
}

/// Session-scoped native host for `@exact/keyboard` executing behind `ModuleDoor` (`Binding::Real`).
pub struct KeyboardNativeHost<E: KeyboardEdge = RealKeyboardEdge> {
    edge: E,
    now_ms: u64,
    emitted_metrics: Vec<Json>,
    queued: BTreeMap<u64, QueuedOp>,
    resumed: BTreeMap<u64, Result<Json, DoorError>>,
}

impl KeyboardNativeHost<RealKeyboardEdge> {
    pub fn new_real(mode: HostClockMode) -> Self {
        Self::new(RealKeyboardEdge::new(mode))
    }
}

impl<E: KeyboardEdge> KeyboardNativeHost<E> {
    pub fn new(edge: E) -> Self {
        Self {
            edge,
            now_ms: 0,
            emitted_metrics: Vec::new(),
            queued: BTreeMap::new(),
            resumed: BTreeMap::new(),
        }
    }

    pub fn edge(&self) -> &E {
        &self.edge
    }

    pub fn is_destroyed(&self) -> bool {
        self.edge.is_destroyed()
    }

    /// Every metrics item the stream has emitted, one per display frame that had a change.
    pub fn emitted_metrics(&self) -> &[Json] {
        &self.emitted_metrics
    }

    /// Records one platform metrics observation; false once the session is destroyed.
    pub fn observe_metrics(&mut self, now_ms: u64, metrics: KeyboardMetrics) -> bool {
        self.now_ms = self.now_ms.max(now_ms);
        self.edge.push_metrics(self.now_ms, metrics)
    }

    /// Drains the frame's coalesced metrics: the emitted item, or none when nothing changed.
    pub fn on_display_frame(&mut self) -> Option<Json> {
        let m = self.edge.drain_on_frame()?;
        let val = keyboard_metrics_json(&m);
        self.emitted_metrics.push(val.clone());
        Some(val)
    }

    /// The reply of a pending request this host's own completion resumed, taken once.
    pub fn take_reply(&mut self, request_id: u64) -> Option<Result<Json, DoorError>> {
        self.resumed.remove(&request_id)
    }

    pub fn set_accessory_items(&mut self, items: Vec<String>) -> bool {
        self.edge.set_accessory_items(items)
    }

    /// Executes `dismiss` through `ModuleDoor` (enforces foreground + target declared support).
    /// `dismiss` declares no resources, so the door never queues it; a queued admission
    /// would still wait for `resume` rather than run.
    pub fn dismiss(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        owner: u64,
        foreground: bool,
    ) -> Result<HostReply, DoorError> {
        let (ctx, admission) = door.admit_call(
            coords,
            PACKAGE_ID,
            "dismiss",
            &BTreeMap::new(),
            owner,
            CallOrigin::App,
            false,
            foreground,
            false,
            None,
            None,
        )?;
        match admission {
            Admission::Acquired(_) | Admission::Inherited(_) => self
                .run_dismiss(door, coords, ctx.request_id)
                .map(HostReply::Done),
            Admission::Queued(_) => {
                self.queued.insert(ctx.request_id, QueuedOp::Dismiss);
                Ok(HostReply::Pending {
                    request_id: ctx.request_id,
                })
            }
        }
    }

    /// Runs the queued operations whose leases a completion granted, and the ones their
    /// completions grant in turn; returns each one's reply by request id.
    pub fn resume(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        woken: Vec<(u64, LeaseId)>,
    ) -> Vec<(u64, Result<Json, DoorError>)> {
        let mut replies = Vec::new();
        let mut ready: VecDeque<u64> = woken.into_iter().map(|(id, _)| id).collect();
        while let Some(request_id) = ready.pop_front() {
            let Some(op) = self.queued.remove(&request_id) else {
                continue;
            };
            let (reply, more) = match op {
                QueuedOp::Dismiss => self.complete_dismiss(door, coords, request_id),
            };
            ready.extend(more.into_iter().map(|(id, _)| id));
            replies.push((request_id, reply));
        }
        replies
    }

    fn run_dismiss(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        request_id: u64,
    ) -> Result<Json, DoorError> {
        let (reply, woken) = self.complete_dismiss(door, coords, request_id);
        let resumed = self.resume(door, coords, woken);
        self.resumed.extend(resumed);
        reply
    }

    fn complete_dismiss(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        request_id: u64,
    ) -> (Result<Json, DoorError>, Vec<(u64, LeaseId)>) {
        let outcome = self.edge.dismiss_keyboard(self.now_ms);
        let wire = outcome.clone().map(|()| Json::Null);
        let woken = match door.deliver_reply_waking(coords, request_id, &wire) {
            (Ok(()), woken) => woken,
            (Err(err), woken) => return (Err(err), woken),
        };
        let reply = outcome
            .map(|()| Json::Null)
            .map_err(|code| DoorError::Custom {
                code,
                message: "keyboard dismiss failed".into(),
            });
        (reply, woken)
    }

    /// Deterministically ends the metrics stream, clears accessories, and destroys the door.
    pub fn destroy(&mut self, door: &mut ModuleDoor, coords: &mut HostCoordinatorRegistry) {
        self.queued.clear();
        self.resumed.clear();
        self.edge.destroy();
        door.destroy(coords);
    }

    /// Runs the canonical `@exact/keyboard` scenario for L0/L1/Real door-alphabet trace parity (E12).
    pub fn run_canonical_scenario(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
    ) -> Result<(), DoorError> {
        self.set_accessory_items(vec!["bold".into(), "done".into()]);
        self.observe_metrics(
            10,
            KeyboardMetrics {
                visible: true,
                height_px: 312,
                duration_ms: 250,
                curve: KeyboardCurve::IosKeyboardSpring,
                focused_field_id: Some("composer".into()),
            },
        );
        let _ = self.on_display_frame();
        self.dismiss(door, coords, 1, true)?;
        let _ = self.on_display_frame();
        self.destroy(door, coords);
        Ok(())
    }
}

pub fn keyboard_metrics_json(m: &KeyboardMetrics) -> Json {
    json!({
        "visible": m.visible,
        "heightPx": m.height_px,
        "durationMs": m.duration_ms,
    })
}
