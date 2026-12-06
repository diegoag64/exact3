//! Deterministic timed multi-pointer gesture test driver (`LLP 1215.000` D4, `E15`).
//!
//! Enables held-clock tests to drive realistic timed drags, flicks with non-zero
//! release velocity, 2-finger pinches/rotations, long-press dwells, and mid-gesture
//! interruptions cleanly against [`GestureArena`] or [`GestureRuntime`].

use crate::engine::Engine;
use crate::gesture::arena::GestureArena;
use crate::gesture::program::GestureProgramEvent;
use crate::gesture::runtime::GestureRuntime;
use crate::gesture::types::{
    EdgeDistances, GestureError, GestureEvent, PointerPhase, PointerSample,
};

/// One timed action in a [`GestureScript`].
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptAction {
    /// Touch down with hit-test node chain (innermost to outermost).
    Down {
        /// Pointer sample (`phase` must be `Down`).
        sample: PointerSample,
        /// Hit-test chain ordered innermost-to-outermost.
        hit_chain: Vec<u64>,
    },
    /// Subsequent pointer sample (`Move`, `Up`, `Cancel`, or `LostCapture`).
    Sample(PointerSample),
    /// Advance arena clock to `time_s` without pointer events.
    Advance(f64),
    /// Detach a node mid-gesture.
    DetachNode(u64),
    /// Disable or enable a node mid-gesture.
    SetNodeEnabled {
        /// Target node ID.
        node: u64,
        /// Whether enabled.
        enabled: bool,
    },
    /// Interrupt all active gestures at `time_s`.
    InterruptAll(f64),
}

/// Composable timed multi-pointer script builder (`LLP 1215.000` D4).
#[derive(Debug, Clone, Default)]
pub struct GestureScript {
    actions: Vec<ScriptAction>,
}

impl GestureScript {
    /// Creates an empty script.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a raw [`ScriptAction`].
    pub fn push(mut self, action: ScriptAction) -> Self {
        self.actions.push(action);
        self
    }

    /// Appends a single-finger linear drag from `from` to `to` over `steps` frames from `t0` to `t1`.
    #[allow(clippy::too_many_arguments)]
    pub fn drag(
        mut self,
        pointer_id: u32,
        hit_chain: &[u64],
        from: [f64; 2],
        to: [f64; 2],
        t0: f64,
        t1: f64,
        steps: usize,
        release: bool,
    ) -> Self {
        let steps = steps.max(1);
        self.actions.push(ScriptAction::Down {
            sample: PointerSample::new(pointer_id, PointerPhase::Down, from[0], from[1], t0),
            hit_chain: hit_chain.to_vec(),
        });
        for i in 1..=steps {
            let frac = i as f64 / steps as f64;
            let x = from[0] + (to[0] - from[0]) * frac;
            let y = from[1] + (to[1] - from[1]) * frac;
            let t = t0 + (t1 - t0) * frac;
            self.actions.push(ScriptAction::Sample(PointerSample::new(
                pointer_id,
                PointerPhase::Move,
                x,
                y,
                t,
            )));
        }
        if release {
            self.actions.push(ScriptAction::Sample(PointerSample::new(
                pointer_id,
                PointerPhase::Up,
                to[0],
                to[1],
                t1,
            )));
        }
        self
    }

    /// Appends a `Down` sample with explicit [`EdgeDistances`].
    pub fn down_at_edge(
        mut self,
        pointer_id: u32,
        hit_chain: &[u64],
        pos: [f64; 2],
        time_s: f64,
        edge: EdgeDistances,
    ) -> Self {
        self.actions.push(ScriptAction::Down {
            sample: PointerSample {
                pointer_id,
                phase: PointerPhase::Down,
                x: pos[0],
                y: pos[1],
                time_s,
                edge,
            },
            hit_chain: hit_chain.to_vec(),
        });
        self
    }

    /// Appends a 2-finger pinch/rotation around `center` from `(r0, a0)` to `(r1, a1)` over `steps` frames.
    #[allow(clippy::too_many_arguments)]
    pub fn two_finger(
        mut self,
        p0: u32,
        p1: u32,
        hit_chain: &[u64],
        center: [f64; 2],
        r0: f64,
        r1: f64,
        a0: f64,
        a1: f64,
        t0: f64,
        t1: f64,
        steps: usize,
        release: bool,
    ) -> Self {
        let steps = steps.max(1);
        let pair_at = |r: f64, a: f64| -> ([f64; 2], [f64; 2]) {
            let dx = r * libm::cos(a);
            let dy = r * libm::sin(a);
            (
                [center[0] - dx, center[1] - dy],
                [center[0] + dx, center[1] + dy],
            )
        };
        let (q0, q1) = pair_at(r0, a0);
        self.actions.push(ScriptAction::Down {
            sample: PointerSample::new(p0, PointerPhase::Down, q0[0], q0[1], t0),
            hit_chain: hit_chain.to_vec(),
        });
        self.actions.push(ScriptAction::Down {
            sample: PointerSample::new(p1, PointerPhase::Down, q1[0], q1[1], t0),
            hit_chain: hit_chain.to_vec(),
        });
        for i in 1..=steps {
            let frac = i as f64 / steps as f64;
            let r = r0 + (r1 - r0) * frac;
            let a = a0 + (a1 - a0) * frac;
            let t = t0 + (t1 - t0) * frac;
            let (m0, m1) = pair_at(r, a);
            self.actions.push(ScriptAction::Sample(PointerSample::new(
                p0,
                PointerPhase::Move,
                m0[0],
                m0[1],
                t,
            )));
            self.actions.push(ScriptAction::Sample(PointerSample::new(
                p1,
                PointerPhase::Move,
                m1[0],
                m1[1],
                t,
            )));
        }
        if release {
            let (e0, e1) = pair_at(r1, a1);
            self.actions.push(ScriptAction::Sample(PointerSample::new(
                p0,
                PointerPhase::Up,
                e0[0],
                e0[1],
                t1,
            )));
            self.actions.push(ScriptAction::Sample(PointerSample::new(
                p1,
                PointerPhase::Up,
                e1[0],
                e1[1],
                t1,
            )));
        }
        self
    }

    /// Replays all actions against `arena`, returning every emitted [`GestureEvent`].
    pub fn run_arena(&self, arena: &mut GestureArena) -> Result<Vec<GestureEvent>, GestureError> {
        let mut out = Vec::new();
        for action in &self.actions {
            match action {
                ScriptAction::Down { sample, hit_chain } => {
                    out.extend(arena.step_down(*sample, hit_chain)?);
                }
                ScriptAction::Sample(s) => {
                    out.extend(arena.step(*s)?);
                }
                ScriptAction::Advance(t) => {
                    out.extend(arena.advance(*t)?);
                }
                ScriptAction::DetachNode(node) => {
                    out.extend(arena.detach_node(*node));
                }
                ScriptAction::SetNodeEnabled { node, enabled } => {
                    out.extend(arena.set_node_enabled(*node, *enabled));
                }
                ScriptAction::InterruptAll(t) => {
                    out.extend(arena.interrupt_all(*t)?);
                }
            }
        }
        Ok(out)
    }

    /// Replays all actions against `runtime` + `engine`, returning every emitted [`GestureProgramEvent`].
    pub fn run_runtime(
        &self,
        runtime: &mut GestureRuntime,
        engine: &mut Engine,
    ) -> Result<Vec<GestureProgramEvent>, GestureError> {
        let mut out = Vec::new();
        for action in &self.actions {
            match action {
                ScriptAction::Down { sample, hit_chain } => {
                    out.extend(runtime.step_down(*sample, hit_chain, engine)?);
                }
                ScriptAction::Sample(s) => {
                    out.extend(runtime.step(*s, engine)?);
                }
                ScriptAction::Advance(t) => {
                    out.extend(runtime.advance(*t, engine)?);
                }
                ScriptAction::DetachNode(node) => {
                    out.extend(runtime.detach_node(*node, engine));
                }
                ScriptAction::SetNodeEnabled { node, enabled } => {
                    if !*enabled {
                        out.extend(runtime.cancel_node(*node, engine));
                    } else {
                        let _ = runtime.arena_mut().set_node_enabled(*node, true);
                    }
                }
                ScriptAction::InterruptAll(t) => {
                    let _ = runtime.arena_mut().interrupt_all(*t)?;
                }
            }
        }
        Ok(out)
    }
}
