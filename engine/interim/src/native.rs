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
            if exact_kernel::invocation::is_modal_target(
                n.props.str(exact_kernel::PropId::SemanticTag),
                n.props.str(exact_kernel::PropId::AccessibilityRole),
                n.props.contains(exact_kernel::PropId::Popover),
            ) {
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
    /// The last accepted decision, or the zero record before one is accepted.
    pub fn native_decision(&self) -> NativeDecision {
        self.native_decision
    }

    pub(super) fn native_target(&self, target: Target, kind: NativeEvent) -> bool {
        #[cfg(not(exact_canvas_field_events))]
        let _ = kind;
        self.runner
            .as_ref()
            .and_then(|runner| runner.kernel().node(target.node))
            .is_some_and(|node| {
                #[cfg(exact_canvas_field_events)]
                if matches!(kind, NativeEvent::Focus | NativeEvent::Blur)
                    && node.node_type != exact_kernel::NodeType::TextInput
                {
                    return false;
                }
                let generation = node.key.generation == target.generation;
                #[cfg(test)]
                let generation =
                    generation || self.native_seed() == crate::native_tests::Seed::Generation;
                generation && node.props.bool(exact_kernel::PropId::Disabled) != Some(true)
            })
    }

    pub(super) fn check_core_native_target(
        &mut self,
        target: Target,
        kind: NativeEvent,
    ) -> Result<(), Verdict> {
        if target.revision == 0 || !self.native_target(target, kind) {
            return Err(Verdict::Dropped);
        }
        #[cfg(all(test, debug_assertions))]
        if self.native_seed() == crate::native_tests::Seed::Walk
            && target.revision == self.scene.snapshot().header.revision
        {
            let kernel = self.runner.as_ref().unwrap().kernel();
            self.scene
                .counted_input_oracle(kernel, &self.at.scene_facts())
                .map_err(|_| Verdict::Dropped)?;
        }
        let shown = self.scene.snapshot();
        #[cfg(test)]
        if self.native_seed() == crate::native_tests::Seed::Latest
            && target.revision != shown.header.revision
        {
            return Err(Verdict::Dropped);
        }
        let item = shown.item(target.node).ok_or(Verdict::Dropped)?;
        if kind == NativeEvent::Activate
            || item.node.flags & (exact_scene::flag::PRESSABLE | exact_scene::flag::EDITABLE) != 0
        {
            shown.resolve(&target).map_err(|_| Verdict::Dropped)?;
        } else {
            let revision = target.revision <= shown.header.revision;
            #[cfg(test)]
            let revision = revision || self.native_seed() == crate::native_tests::Seed::Revision;
            if !revision
                || target.generation != item.node.generation
                || item.node.flags & exact_scene::flag::DISABLED != 0
                || shown.inert(target.node)
            {
                return Err(Verdict::Dropped);
            }
        }
        let kernel = self.runner.as_ref().ok_or(Verdict::Dropped)?.kernel();
        #[cfg(debug_assertions)]
        if self.at.input_seed == Facts::SKIP_DIALOG_CONTROL
            && item.node.flags & (exact_scene::flag::PRESSABLE | exact_scene::flag::EDITABLE) == 0
        {
            return Ok(());
        }
        if self.scene.has_authored_inert(kernel) {
            if !self.scene.live_control(
                kernel,
                &self.at.scene_facts(),
                target,
                exact_scene::LiveInput::Control {
                    authored: true,
                    host_cover: true,
                },
            ) {
                return Err(Verdict::Dropped);
            }
        }
        Ok(())
    }

    pub(super) fn native_event(
        &mut self,
        publisher: Publisher,
        target: Target,
        kind: NativeEvent,
        request: u64,
        value: String,
    ) -> Verdict {
        if !self.accepts_input_publisher(publisher) {
            return Verdict::OutOfOrder;
        }
        if self.runner.is_none() {
            return Verdict::Ended;
        }
        if !self.native_target(target, kind) {
            return Verdict::Dropped;
        }
        #[cfg(exact_canvas_field_events)]
        if matches!(kind, NativeEvent::Focus | NativeEvent::Blur) {
            return self.native_field_event(target, kind);
        }
        if let Some(carrier) = &self.dialogs {
            return (carrier.hooks().observe)(self, publisher, target, kind, request, value);
        }
        self.dispatch_native(target, kind, request, value)
    }

    pub(super) fn dispatch_native(
        &mut self,
        target: Target,
        kind: NativeEvent,
        request: u64,
        value: String,
    ) -> Verdict {
        let runner = self.runner.as_mut().expect("the live target has a runner");
        let mut allowed = false;
        let mut dispatch = |kind, raw| {
            if runner.handlers_of(target.node).contains(&kind) {
                runner.dispatch(target.node, raw).map(|_| ())
            } else {
                Ok(())
            }
        };
        let result = match kind {
            NativeEvent::Key | NativeEvent::HoverEnter | NativeEvent::HoverLeave => {
                unreachable!("a captured input selects its reader before legacy dispatch")
            }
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
                    #[cfg(test)]
                    if self.native_seed() == crate::native_tests::Seed::CommitVerdict {
                        return Verdict::CommitRefused;
                    }
                }
                allowed = commands.is_empty();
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
        let verdict = committed(&mut self.at.refusal, result);
        if verdict == Verdict::Accepted {
            self.native_decision =
                NativeDecision::new(request, target.node, target.generation, u32::from(allowed));
        }
        verdict
    }

    #[cfg(exact_canvas_field_events)]
    fn native_field_event(&mut self, target: Target, kind: NativeEvent) -> Verdict {
        let runner = self.runner.as_mut().expect("the live field has a runner");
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
