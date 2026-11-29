use super::{QueuedLog, Trace};
use std::{cell::RefCell, rc::Rc};

struct Detached {
    capsule: bool,
    generation: usize,
    log: QueuedLog,
}

/// Owns input tracing. Detaching retains its identity and log; dropping releases them.
pub struct InputRecording {
    trace: Rc<RefCell<Trace>>,
    detached: Option<Detached>,
}
impl InputRecording {
    pub(super) fn new(trace: Rc<RefCell<Trace>>) -> Self {
        Self {
            trace,
            detached: None,
        }
    }
    /// Whether this recording owns the world's live input log.
    pub fn is_attached(&self) -> bool {
        self.detached.is_none()
    }
    /// Releases tracing for another recorder, retaining this recording's exact log.
    pub fn detach(&mut self) {
        if self.is_attached() {
            let mut trace = self.trace.borrow_mut();
            self.detached = Some(Detached {
                generation: trace.generation,
                capsule: trace.capsule,
                log: std::mem::take(&mut trace.log),
            });
            trace.active = false;
        }
    }
    /// Resumes this recording. Refuses an active owner: detach that recorder first.
    /// Generations allocated while detached remain spent.
    pub fn attach(&mut self) {
        if self.is_attached() {
            return;
        }
        let mut trace = self.trace.borrow_mut();
        assert!(
            !trace.active,
            "input recording already owned; finish that recorder first"
        );
        let detached = self.detached.take().expect("a detached recording");
        trace.generation = detached.generation;
        trace.capsule = detached.capsule;
        trace.log = detached.log;
        trace.active = true;
    }
}
impl Drop for InputRecording {
    fn drop(&mut self) {
        if self.is_attached() {
            let mut trace = self.trace.borrow_mut();
            trace.active = false;
            trace.log = Rc::default();
        }
    }
}

impl crate::Sim {
    /// Refuses a capsule start or reattachment with a development message pending.
    pub fn check_capsule_inputs(&self) -> Result<(), crate::Refused> {
        if self.input.pending.development_pending() {
            return Err(crate::Refused::Content(crate::development::recording()));
        }
        Ok(())
    }
    /// Owns capsule tracing, refusing unmarked development input before it can enter a save or frame.
    pub fn record_capsule_inputs(&self) -> Result<crate::InputRecording, crate::Refused> {
        self.check_capsule_inputs()?;
        let recording = self.record_inputs();
        self.trace.borrow_mut().capsule = true;
        Ok(recording)
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use std::rc::Rc;

    struct Empty;
    impl Game for Empty {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }

    #[test]
    fn a_detached_trace_keeps_its_log_and_spends_candidate_generations() {
        let mut sim = Sim::new::<Empty>((), 0, Identity::default()).unwrap();
        let mut original = sim.record_inputs();
        sim.input(InputEvent {
            at: Tick(0),
            player: Player(0),
            kind: InputKind::Pressed("jump".into()),
        })
        .unwrap();
        let held = sim.checkpoint();
        let log = original.trace.borrow().log.clone();
        let owners = Rc::strong_count(&log);
        let mut spent = 0;
        for _ in 0..8 {
            original.detach();
            let candidate = sim.record_inputs();
            let trace = candidate.trace.borrow();
            assert!(trace.generation > spent);
            spent = trace.generation;
            let candidate_log = Rc::downgrade(&trace.log);
            drop(trace);
            drop(candidate);
            assert!(candidate_log.upgrade().is_none());
            original.attach();
            assert!(Rc::ptr_eq(&log, &original.trace.borrow().log));
            assert_eq!(Rc::strong_count(&log), owners);
        }
        sim.restore(&held).unwrap();
        original.detach();
        let next = sim.record_inputs();
        assert!(next.trace.borrow().generation > spent);
        drop(original);
        assert!(next.trace.borrow().active);
        assert!(matches!(
            sim.restore(&held),
            Err(Refused::RestoreOtherRecording)
        ));
    }
}
