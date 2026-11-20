//! Optional platform events use the copied runner's existing authored handlers.
use super::*;
use exact_scene::{NativeDecision, NativeEvent, Target};
impl<S: Answering> Interim<S> {
    pub(super) fn native_blocks(&mut self) -> Result<(), String> {
        #[cfg(exact_canvas_draw)]
        if self
            .draw_surfaces
            .as_ref()
            .is_some_and(|selection| !selection.native_blocks)
        {
            return Ok(());
        }
        let Some(r) = self.runner.as_mut() else {
            return Ok(());
        };
        let k = r.kernel();
        let mut stack = k.roots();
        let mut ids = vec![];
        while let Some(id) = stack.pop() {
            #[cfg(all(exact_canvas_draw, debug_assertions))]
            self.draw_native_visits
                .update(|[nodes, rows]| [nodes + 1, rows]);
            let n = k.node(id).ok_or("native layout node disappeared")?;
            stack.extend(n.children());
            if n.props.str(exact_kernel::PropId::SemanticTag) == Some("dialog") {
                ids.push(id);
            }
        }
        let pressed = self.native_pressed();
        let r = self.runner.as_mut().unwrap();
        let k = r.kernel();
        let mut stack = k.roots();
        let mut covers = vec![];
        while let Some(id) = stack.pop() {
            #[cfg(all(exact_canvas_draw, debug_assertions))]
            self.draw_native_visits
                .update(|[nodes, rows]| [nodes + 1, rows]);
            let n = k.node(id).ok_or("native route disappeared")?;
            stack.extend(n.children());
            if n.props.contains(exact_kernel::PropId::NavigationKey) {
                if let Some(shape) = k.header_shape(
                    id,
                    n.props.str(exact_kernel::PropId::NavigationBack),
                    true,
                    &|id| pressed.contains(&id),
                ) {
                    covers.push((
                        shape.header,
                        n.props.str(exact_kernel::PropId::NavigationBar) != Some("none"),
                    ));
                }
            }
        }
        for (id, covered) in covers {
            r.kernel_mut()
                .set_host_cover(id, covered.then_some(exact_kernel::HostCover::Whole))
                .map_err(|e| e.to_string())?;
        }
        for id in ids {
            r.kernel_mut()
                .set_host_block(
                    id,
                    Some(exact_kernel::HostBlock {
                        width: exact_kernel::BlockAxis::Is(self.viewport.width),
                        height: exact_kernel::BlockAxis::Fit(self.viewport.height),
                        tactic: Default::default(),
                    }),
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn native_pressed(&self) -> std::collections::BTreeSet<u32> {
        self.runner
            .as_ref()
            .map(|r| {
                #[cfg(all(exact_canvas_draw, debug_assertions))]
                let handlers = {
                    let handlers = r.handlers();
                    self.draw_native_visits
                        .update(|[nodes, rows]| [nodes, rows + handlers.len()]);
                    handlers
                };
                #[cfg(not(all(exact_canvas_draw, debug_assertions)))]
                let handlers = r.handlers();
                handlers
                    .iter()
                    .filter(|(_, h)| h.contains(&exact_plan::EventKind::Press))
                    .map(|(id, _)| *id)
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn native_decision(&self) -> NativeDecision {
        self.native_decision
    }
    pub(super) fn native_event(
        &mut self,
        target: Target,
        kind: NativeEvent,
        request: u64,
        value: String,
    ) -> Verdict {
        #[cfg(exact_canvas_field_events)]
        if matches!(kind, NativeEvent::Focus | NativeEvent::Blur) {
            return self.native_field_event(target, kind);
        }
        self.native_decision = NativeDecision::new(request, target.node, target.generation, 0);
        let Some(runner) = self.runner.as_mut() else {
            return Verdict::Ended;
        };
        let Some(node) = runner.kernel().node(target.node) else {
            return Verdict::Dropped;
        };
        if node.key.generation != target.generation
            || node.props.bool(exact_kernel::PropId::Disabled) == Some(true)
        {
            return Verdict::Dropped;
        }
        let mut dispatch = |kind, raw| {
            if runner.handlers_of(target.node).contains(&kind) {
                runner.dispatch(target.node, raw).map(|_| ())
            } else {
                Ok(())
            }
        };
        let result = match kind {
            NativeEvent::Activate => dispatch(exact_plan::EventKind::Press, Raw::Press),
            NativeEvent::Close => dispatch(exact_plan::EventKind::Close, Raw::Close),
            #[cfg(exact_canvas_field_events)]
            NativeEvent::Focus | NativeEvent::Blur => unreachable!("a field event has no decision"),
            NativeEvent::RequestClose => {
                // A cancellation decision belongs to this input, never an older command.
                if !runner.take_commands().is_empty() {
                    self.at.refusal=Some("native close request has unhandled commands; implement their platform carrier".into());
                    return Verdict::CommitRefused;
                }
                let result = if runner
                    .handlers_of(target.node)
                    .contains(&exact_plan::EventKind::Cancel)
                {
                    #[cfg(exact_canvas_draw)]
                    if self.draw_surfaces.is_some() {
                        runner.dispatch_canvas_cancel(target.node).map(|_| ())
                    } else {
                        runner.dispatch(target.node, Raw::Cancel).map(|_| ())
                    }
                    #[cfg(not(exact_canvas_draw))]
                    runner.dispatch(target.node, Raw::Cancel).map(|_| ())
                } else {
                    Ok(())
                };
                let commands = runner.take_commands();
                if let Some(other) = commands.iter().find(|c| c.name != "preventDefault") {
                    self.at.refusal=Some(format!("native cancel command `{}` needs a platform carrier; remove it or implement that carrier",other.name));
                    return Verdict::CommitRefused;
                }
                self.native_decision.allowed = u32::from(result.is_ok() && commands.is_empty());
                result
            }
            NativeEvent::Navigate => {
                let mut at = Some(target.node);
                let mut root = None;
                while let Some(id) = at {
                    if runner
                        .handlers_of(id)
                        .contains(&exact_plan::EventKind::Navigate)
                    {
                        root = Some(id);
                        break;
                    }
                    at = runner.kernel().node(id).and_then(|n| n.parent);
                }
                if let Some(root) = root {
                    runner.dispatch(root, Raw::Navigate(value)).map(|_| ())
                } else {
                    runner.host_go(&value).map(|_| ())
                }
            }
        };
        committed(&mut self.at.refusal, result)
    }

    #[cfg(exact_canvas_field_events)]
    fn native_field_event(&mut self, target: Target, kind: NativeEvent) -> Verdict {
        let Some(runner) = self.runner.as_mut() else {
            return Verdict::Ended;
        };
        let Some(node) = runner.kernel().node(target.node) else {
            return Verdict::Dropped;
        };
        if node.key.generation != target.generation
            || node.node_type != exact_kernel::NodeType::TextInput
            || node.props.bool(exact_kernel::PropId::Disabled) == Some(true)
        {
            return Verdict::Dropped;
        }
        let (event, input) = if kind == NativeEvent::Focus {
            (exact_plan::EventKind::Focus, Raw::Focus)
        } else {
            (exact_plan::EventKind::Blur, Raw::Blur)
        };
        if !runner.handlers_of(target.node).contains(&event) {
            return Verdict::Accepted;
        }
        committed(&mut self.at.refusal, runner.dispatch(target.node, input))
    }
}
