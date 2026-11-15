use super::*;
use exact_plan::Value;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpaired_runner_work_fails_the_checked_response() {
        for refuse in [false, true] {
            let prepared = Prepared::compile(Fixture::RetiredReply).unwrap();
            let mut subject = prepared.subject(PressMode::Posted);
            for command in Fixture::RetiredReply.setup() {
                subject.step(command);
            }
            subject
                .runner
                .as_mut()
                .unwrap()
                .act("a1", vec![Value::Bool(false)])
                .unwrap();
            if refuse {
                subject.step(Command::RefuseNext);
            }
            let response = subject.step(Command::Delay);
            assert!(!subject.mismatches.is_empty());
            assert_ne!(
                response.verdict,
                Verdict::Delayed,
                "unpaired work must affect the checked result"
            );
        }
    }
}

#[cfg(test)]
mod timer_identity_regression {
    use super::*;

    #[test]
    fn rearming_at_the_same_deadline_does_not_revive_the_old_instance() {
        let prepared = Prepared::compile(Fixture::Timer).unwrap();
        let mut subject = prepared.subject(PressMode::Posted);
        for command in Fixture::Timer.setup() {
            subject.step(command);
        }
        let old = subject.bindings[&1].clone();
        assert!(subject.settle_action(0, false));
        let runner = subject.runner.as_ref().unwrap();
        assert_eq!(runner.timer_due_ms(), Some(1.0));
        assert!(!old.held(runner));
    }
}

#[cfg(test)]
mod retained_timer_regression {
    use super::*;

    #[test]
    fn an_earlier_refused_timer_keeps_the_selected_firing_pending() {
        let mut prepared = Prepared::compile(Fixture::Timer).unwrap();
        let source = include_str!("../../apps/timer.contract")
            .replace("after(1, fire)", "after(2, fire)")
            .replace("  state serial = 0", "  state blocking = false\n  state serial = 0")
            .replace("  task ticking", "  task blocker when armed and blocking key=serial\n    after(2, blockedFire)\n  task ticking")
            .replace("  action configure", "  action enableBlocker\n    blocking = true\n  action blockedFire\n    divisor = 0\n  action configure");
        prepared.plan = std::sync::Arc::new(contract::compile(&source).unwrap());
        let mut subject = prepared.subject(PressMode::Posted);
        for command in Fixture::Timer.setup() {
            subject.step(command);
        }
        subject.step(Command::RefuseNext);
        subject
            .runner
            .as_mut()
            .unwrap()
            .act("enableBlocker", vec![])
            .unwrap();
        let response = subject.step(Command::Deliver {
            ticket: 1,
            completion: Completion {
                sequence: 0,
                answer: Answer::Value(1),
            },
        });
        assert_eq!(subject.runner.as_ref().unwrap().timer_due_ms(), Some(2.0));
        assert_eq!(
            response.observation.capabilities[0].status,
            Status::Pending { next: 0 }
        );
    }
}
