//! Virtual clock turns and runner-owned collection feedback (LLP 1172.025 A2a).
use super::*;
use exact_runner::{CollectionFeedback, RowMeasurement};
impl<S: Answering> Interim<S> {
    /// The lists and scroll views mounted now, in tree order: the nodes a scroll reaches,
    /// read from the kernel, so a walk finds them where the scene cannot be read.
    pub fn scrollable(&self) -> Vec<Node> {
        let Some(runner) = &self.runner else {
            return vec![];
        };
        let kernel = runner.kernel();
        let (mut stack, mut out) = (kernel.roots(), vec![]);
        stack.reverse();
        while let Some(id) = stack.pop() {
            let Some(n) = kernel.node(id) else { continue };
            if matches!(
                n.node_type,
                exact_kernel::NodeType::List | exact_kernel::NodeType::ScrollView
            ) {
                out.push(id);
            }
            stack.extend(n.children().into_iter().rev());
        }
        out
    }
    pub(super) fn input(&mut self, event: Event, within: bool) -> Verdict {
        match event {
            // A platform's scroll report, resolved inside the observation's turn: the list's
            // window and edges read it there, as they read a posted scroll in its own.
            Event::Scroll { node, motion, .. } if within => {
                match self.scroll_position(node, motion) {
                    Ok(position) => self.scroll(node, motion, position),
                    Err(v) => v,
                }
            }
            Event::Clock { by_ms } => self.clock(by_ms, None),
            Event::Scroll { node, motion, .. } => self.scroll_turn(node, motion),
            // Cannot happen: `run` sends only scroll and clock, an observation resolves only
            // to a scroll, and a live clock's part sends only these.
            _ => unreachable!("input part receives only scroll and clock"),
        }
    }
    #[inline(never)]
    pub(super) fn scroll_turn(&mut self, node: Node, motion: ScrollMotion) -> Verdict {
        let verdict = self.turn(
            Cause::Event(Event::Scroll {
                node,
                motion,
                position: None,
            }),
            |me| match me.scroll_position(node, motion) {
                Ok(position) => me.scroll(node, motion, position),
                Err(v) => v,
            },
        );
        if verdict == Verdict::Accepted {
            let position = self.scroll_position(node, ScrollMotion::By(0.0)).ok();
            self.at.turns.last_mut().expect("scroll turn").cause = Cause::Event(Event::Scroll {
                node,
                motion,
                position,
            });
        }
        verdict
    }
    pub(super) fn scroll_position(
        &mut self,
        node: Node,
        motion: ScrollMotion,
    ) -> Result<ScrollPosition, Verdict> {
        self.layout_input().map_err(|_| Verdict::AppRefused)?;
        let r = self.runner.as_ref().ok_or(Verdict::Ended)?;
        let n = r.kernel().node(node).ok_or(Verdict::AppRefused)?;
        if !matches!(
            n.node_type,
            exact_kernel::NodeType::List | exact_kernel::NodeType::ScrollView
        ) {
            return Err(Verdict::AppRefused);
        }
        let c = r.collection(node);
        let feedback = self.geometry(node, 0.0)?;
        let (_, top, _, bottom) = r
            .kernel()
            .resolved_border(n.key)
            .ok_or(Verdict::AppRefused)?;
        let port = feedback
            .as_ref()
            .map_or((n.frame.height - top - bottom) as f64, |g| g.port_main);
        let extent = c.map_or(n.content.1 as f64, |c| {
            let g = feedback.as_ref().expect("collection geometry");
            c.total_extent + g.padding.iter().sum::<f64>()
        });
        let maximum = (extent - port).max(0.0);
        let old = self.at.scrolls.get(&node).copied().unwrap_or(0.0);
        let offset = match motion {
            ScrollMotion::Start => 0.0,
            ScrollMotion::End => maximum,
            ScrollMotion::By(by) => old + by,
            ScrollMotion::Offset(at) => at,
        };
        if !offset.is_finite() {
            return Err(Verdict::AppRefused);
        }
        Ok(ScrollPosition {
            offset: offset.clamp(0.0, maximum),
            maximum,
        })
    }
    fn geometry(&self, node: Node, offset: f64) -> Result<Option<CollectionFeedback>, Verdict> {
        let r = self.runner.as_ref().ok_or(Verdict::Ended)?;
        let Some(c) = r.collection(node) else {
            return Ok(None);
        };
        let k = r.kernel();
        let n = k.node(node).ok_or(Verdict::AppRefused)?;
        let (left, top, right, bottom) = k.layout_padding(n.key).ok_or(Verdict::AppRefused)?;
        let (bl, bt, br, bb) = k.resolved_border(n.key).ok_or(Verdict::AppRefused)?;
        let horizontal = c.axis == exact_runner::ListAxis::Horizontal;
        let (main, cross, padding, across) = if horizontal {
            (
                n.frame.width - bl - br,
                n.frame.height - bt - bb,
                [left, right],
                top + bottom,
            )
        } else {
            (
                n.frame.height - bt - bb,
                n.frame.width - bl - br,
                [top, bottom],
                left + right,
            )
        };
        let measurements = c
            .rows
            .iter()
            .map(|row| {
                let n = k.node(row.view).ok_or(Verdict::AppRefused)?;
                Ok(RowMeasurement {
                    view: row.view,
                    epoch: row.epoch,
                    size: if horizontal {
                        n.frame.width
                    } else {
                        n.frame.height
                    } as f64,
                })
            })
            .collect::<Result<Vec<_>, Verdict>>()?;
        Ok(Some(CollectionFeedback {
            view: node,
            revision: c.revision,
            scroll_sequence: c.scroll_sequence + 1,
            offset: offset - padding[0] as f64,
            port_main: main.max(0.0) as f64,
            port_cross: cross.max(0.0) as f64,
            cross: (cross - across).max(0.0) as f64,
            padding: padding.map(f64::from),
            measurements,
            focus_view: None,
            interaction_view: None,
        }))
    }
    pub(super) fn scroll(
        &mut self,
        node: Node,
        motion: ScrollMotion,
        position: ScrollPosition,
    ) -> Verdict {
        let mut offset = position.offset;
        // A report can mount a new window. Lay it out and report its actual rows
        // before returning; estimates alone cannot re-arm a measured edge.
        for _ in 0..10000 {
            if self.layout_input().is_err() {
                return Verdict::AppRefused;
            }
            let feedback = match self.geometry(node, offset) {
                Ok(Some(g)) => g,
                Ok(None) => {
                    self.at.scrolls.insert(node, offset);
                    return Verdict::Accepted;
                }
                Err(v) => return v,
            };
            let before = feedback.padding[0];
            let r = self.runner.as_mut().expect("open");
            let error = match r.collection_feedback(feedback) {
                Ok(a) => a.error,
                Err(e) => Some(e),
            };
            if let Some(e) = error {
                self.at.refusal = Some(format!("{e:?}"));
                return Verdict::CommitRefused;
            }
            // The edge action the report ran can remove its own list: the scroll ends there.
            let Some(c) = r.collection(node) else {
                self.at.scrolls.remove(&node);
                return Verdict::Accepted;
            };
            if let Some(correction) = c.correction {
                offset = correction.offset + before;
            }
            self.at.scrolls.insert(node, offset);
            let measured = c.rows.iter().all(|row| row.measured);
            let settled = match self.scroll_position(
                node,
                match motion {
                    ScrollMotion::End => ScrollMotion::End,
                    _ => ScrollMotion::By(0.0),
                },
            ) {
                Ok(p) => p.offset,
                Err(v) => return v,
            };
            if measured && settled == offset {
                return Verdict::Accepted;
            }
            offset = settled;
            self.at.scrolls.insert(node, offset);
        }
        self.at.refusal =
            Some("collection geometry did not settle; reduce the edge action's work".into());
        Verdict::AppRefused
    }
    #[inline(never)]
    /// `refused` names why this clock input cannot move the session clock, if it cannot.
    pub(super) fn clock(&mut self, by_ms: Option<f64>, refused: Option<&'static str>) -> Verdict {
        let Some(r) = &self.runner else {
            return Verdict::Ended;
        };
        let now = r.now_ms();
        let end = by_ms
            .map(|by| now + by)
            .or_else(|| r.timer_due_ms())
            .unwrap_or(now);
        if refused.is_some() || !end.is_finite() || end < now || end > 9007199254740991.0 {
            return self.turn(Cause::Event(Event::Clock { by_ms }), |me| {
                me.at.refusal = refused.map(String::from);
                Verdict::AppRefused
            });
        }
        for _ in 0..10000 {
            let r = self.runner.as_ref().expect("open");
            let now = r.now_ms();
            let next = r
                .timer_due_ms()
                .filter(|due| *due <= end)
                .map(|due| due.max(now))
                .unwrap_or(end);
            let verdict = self.turn(
                Cause::Event(Event::Clock {
                    by_ms: Some(next - now),
                }),
                |me| {
                    let a = me.runner.as_mut().expect("open").advance_one_timed(next);
                    match a.error {
                        None => Verdict::Accepted,
                        Some(e) => {
                            me.at.refusal = Some(format!("{e:?}"));
                            Verdict::CommitRefused
                        }
                    }
                },
            );
            if verdict != Verdict::Accepted {
                return verdict;
            }
            let r = self.runner.as_ref().expect("open");
            if r.now_ms() >= end && r.timer_due_ms().is_none_or(|due| due > end) {
                return verdict;
            }
        }
        Verdict::AppRefused
    }
}

/// A statically selected entry, measured beside the shared host's input callbacks.
/// Hosts with a concrete session type use the shared engine; this wrapper fixes its entry.
pub struct Selected<const INPUTS: bool>(Interim);
impl<const INPUTS: bool> std::ops::Deref for Selected<INPUTS> {
    type Target = Interim;
    fn deref(&self) -> &Interim {
        &self.0
    }
}
impl<const INPUTS: bool> std::ops::DerefMut for Selected<INPUTS> {
    fn deref_mut(&mut self) -> &mut Interim {
        &mut self.0
    }
}
impl<const INPUTS: bool> Selected<INPUTS> {
    pub fn from_plan_inputs<const ENABLED: bool>(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: impl Into<Linked>,
    ) -> Result<Self, String> {
        assert_eq!(INPUTS, ENABLED);
        Interim::from_plan_inputs::<false>(plan, session, host, viewport, links).map(Self)
    }
    pub(super) fn input_event(&mut self, event: Event, within: bool) -> Verdict {
        if INPUTS {
            self.0.input(event, within)
        } else {
            Verdict::AppRefused
        }
    }
}
impl<S: Answering> Interim<S> {
    /// A live clock's input part: an interval moves the session clock to the host's reading;
    /// a settle to the next deadline would move it past that reading, so it is refused.
    fn live_input(&mut self, event: Event, within: bool) -> Verdict {
        if let Event::Clock { by_ms: None } = event {
            let why = "a live clock moves to the host's reading: post `Clock` with the reading less the deadline's `now_ms`";
            return self.clock(None, Some(why));
        }
        self.input(event, within)
    }
}
// Inline, so that only a host that lends a clock or reads a deadline instantiates these: an
// unused copy would take part in the release link's function merging.
impl Deadlines for Interim {
    #[inline]
    fn live_clock(&mut self, now_ms: Box<dyn FnMut() -> f64>) -> Verdict {
        let Some(runner) = self.runner.as_mut() else {
            return Verdict::Ended;
        };
        runner.set_live_clock(Some(now_ms));
        self.input = Self::live_input;
        Verdict::Accepted
    }
    #[inline]
    fn deadline(&self) -> Option<Deadline> {
        let r = self.runner.as_ref()?;
        Some(Deadline {
            at_ms: r.timer_due_ms()?,
            now_ms: r.now_ms(),
            tolerance_ms: r.timer_tolerance_ms(),
        })
    }
}

/// The calling engine lends the selected timer the same clock and deadline as the core engine.
impl<S: Answering> Deadlines for Calling<S> {
    fn live_clock(&mut self, now_ms: Box<dyn FnMut() -> f64>) -> Verdict {
        let me = self.interim();
        let Some(runner) = me.runner.as_mut() else {
            return Verdict::Ended;
        };
        runner.set_live_clock(Some(now_ms));
        me.input = Interim::live_input;
        Verdict::Accepted
    }

    fn deadline(&self) -> Option<Deadline> {
        let runner = self.runner.as_ref()?;
        Some(Deadline {
            at_ms: runner.timer_due_ms()?,
            now_ms: runner.now_ms(),
            tolerance_ms: runner.timer_tolerance_ms(),
        })
    }
}
