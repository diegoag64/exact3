//! The Return receiver selected by a plan with a native field submit handler.
use super::*;
use exact_kernel::FieldKind;

pub(crate) type Receive<S> = fn(Input<'_, S>) -> Verdict;

pub(crate) enum Input<'a, S: Answering> {
    Advertise(&'a NodeRef<'a>),
    Raw,
    Refused(&'a mut Interim<S>, u64),
    Core(&'a mut Interim<S>, u64, u32, Target),
    Companion(
        &'a mut Interim<S>,
        Target,
        &'a Target,
        Option<&'a dyn CompanionInput<S>>,
    ),
    #[cfg(exact_canvas_draw)]
    Translate {
        event: &'a mut Event,
        outer: u64,
        inner: u64,
        latest: u64,
    },
}

impl<S: Answering> Interim<S> {
    /// Enable captured Return for a plan with a native field submit handler.
    pub fn install_field_submit(&mut self) {
        self.input_slots.submit = Some(receive);
    }
}

#[inline(never)]
fn receive<S: Answering>(input: Input<'_, S>) -> Verdict {
    match input {
        Input::Advertise(node) => {
            if single_line_field(node) && node.props.bool(PropId::Disabled) != Some(true) {
                Verdict::Accepted
            } else {
                Verdict::Dropped
            }
        }
        Input::Raw => Verdict::WrongSession,
        Input::Refused(engine, revision) => {
            if let Some(fields) = &mut engine.input_slots.fields {
                fields.refused(revision);
            }
            Verdict::Accepted
        }
        Input::Core(engine, revision, generation, target) => {
            if revision != target.revision
                || generation != target.generation
                || engine
                    .input_slots
                    .fields
                    .as_ref()
                    .is_some_and(|fields| fields.was_refused(revision))
                || !engine.scene.snapshot().field_accepts_submit(target.node)
                || engine.check_core_reader_target(target).is_err()
            {
                return Verdict::Dropped;
            }
            run_field_submit(engine, target)
        }
        Input::Companion(engine, target, submitted, companion) => {
            if target.revision == 0
                || *submitted != target
                || !companion.is_some_and(|scene| scene.admits(engine, target, flag::FIELDSUBMIT))
            {
                return Verdict::Dropped;
            }
            run_field_submit(engine, target)
        }
        #[cfg(exact_canvas_draw)]
        Input::Translate {
            event,
            outer,
            inner,
            latest,
        } => {
            if let Event::Submit { target } = event {
                if target.revision != outer || latest != inner {
                    return Verdict::Dropped;
                }
                target.revision = inner;
            }
            Verdict::Accepted
        }
    }
}

fn run_field_submit<S: Answering>(engine: &mut Interim<S>, target: Target) -> Verdict {
    if engine.selected_text().is_none()
        || !engine
            .runner
            .as_ref()
            .and_then(|runner| runner.kernel().node(target.node))
            .is_some_and(|node| single_line_field(&node))
        || !engine.live_reader(target, EventKind::Submit)
    {
        return Verdict::Dropped;
    }
    engine.turn(Cause::Event(Event::Submit { target }), |engine| {
        engine.reader_event(target.node, Raw::Submit)
    })
}

fn single_line_field(node: &NodeRef<'_>) -> bool {
    node.node_type == NodeType::TextInput
        && FieldKind::from_props(&node.props) != FieldKind::Textarea
}
