use super::*;
use std::{cell::RefCell, rc::Rc};

struct Recording {
    history: Rc<RefCell<History>>,
    seed: bool,
    renewed: Option<exact_game_core::InputRecording>,
}
impl Tape for Recording {
    fn input(&mut self, sim: &mut Sim, event: InputEvent) -> Result<(), Fragment> {
        self.history
            .borrow_mut()
            .input(sim, event)
            .map_err(Error::into_fragment)
    }
    fn before(&mut self, sim: &mut Sim) -> Result<(), Fragment> {
        self.history
            .borrow_mut()
            .before(sim)
            .map_err(Error::into_fragment)
    }
    fn after(&mut self, sim: &mut Sim) -> Result<(), Fragment> {
        sim.confirm(Tick(sim.tick().0 - 1)).unwrap();
        self.history
            .borrow_mut()
            .after(sim)
            .map_err(Error::into_fragment)
    }
    fn detach(&mut self, sim: Option<&Sim>) {
        self.history.borrow_mut().detach(sim);
    }
    fn attach(&mut self, sim: &Sim) -> Result<(), Fragment> {
        if self.seed {
            self.renewed = Some(sim.record_inputs());
            return Ok(());
        }
        self.history
            .borrow_mut()
            .attach(sim)
            .map_err(Error::into_fragment)
    }
}

fn unchanged(mode: u8, seed: bool, queued: bool) -> Result<(), String> {
    let mut s = session(None);
    let mut kept = None;
    s.tape(|sim| {
        let history = Rc::new(RefCell::new(
            History::start(sim, None).map_err(Error::into_fragment)?,
        ));
        kept = Some(history.clone());
        Ok(Box::new(Recording {
            history,
            seed,
            renewed: None,
        }))
    })?;
    let kept = kept.unwrap();
    if queued {
        s.input(press(0))?;
    }
    s.advance(1)?;
    if queued {
        s.input(pointer(1, 0, Down, 3))?;
    }
    s.hold()?;
    let state = |s: &mut Session| {
        s.read(|sim| {
            (
                sim.tick(),
                sim.hash(),
                sim.save(),
                sim.input_cursor(),
                sim.inputs_queued(0).unwrap(),
            )
        })
    };
    let before = state(&mut s)?;
    let capsule = kept.borrow_mut().capsule().unwrap().encode();
    if mode == 3 {
        let mut old = s.untape().ok_or("no tape")?;
        s.tape(|sim| {
            old.attach(sim)?;
            Ok(old)
        })?;
    } else {
        let refused = s
            .tape(|sim| {
                match mode {
                    0 => {
                        Recorder::under(sim, Policy::claim::<Trails>(None))
                            .map_err(Error::into_fragment)?;
                    }
                    1 => {
                        Supply::new(Capsule::decode(&capsule).unwrap(), sim)
                            .map_err(Error::into_fragment)?;
                    }
                    2 => {
                        let _candidate = Recorder::under(sim, Policy::Rolling { every: 64 })
                            .map_err(Error::into_fragment)?;
                        return Err(Fragment::new(
                            "this session requires history; install a history tape".into(),
                            "E0000",
                            vec![],
                        ));
                    }
                    _ => unreachable!(),
                }
                panic!("the replacement must refuse");
            })
            .err()
            .ok_or("the replacement was accepted")?;
        assert_eq!(refused.code, ["E0511", "E0979", "E0000"][mode as usize]);
    }
    let after_attempt = state(&mut s)?;
    s.rewind()?;
    assert_eq!(
        after_attempt, before,
        "the attempt changed the world or trace"
    );
    assert_eq!(
        state(&mut s)?,
        before,
        "rewind changed the held world or trace"
    );
    assert_eq!(kept.borrow_mut().capsule().unwrap().encode(), capsule);
    s.advance(1)?;
    let capsule = kept.borrow_mut().capsule().unwrap();
    assert_eq!(replayed(&capsule)?, s.hash()?);
    Ok(())
}

#[test]
fn a_refused_claim_preserves_the_held_recording() {
    for queued in [false, true] {
        assert_eq!(unchanged(0, false, queued), Ok(()));
    }
}
#[test]
fn a_refused_supply_preserves_the_held_recording() {
    for queued in [false, true] {
        assert_eq!(unchanged(1, false, queued), Ok(()));
    }
}
#[test]
fn a_refused_policy_preserves_the_held_recording() {
    for queued in [false, true] {
        assert_eq!(unchanged(2, false, queued), Ok(()));
    }
}
#[test]
fn untape_and_retape_preserve_the_held_recording() {
    for queued in [false, true] {
        assert_eq!(unchanged(3, false, queued), Ok(()));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_reattachment_with_a_new_generation_is_refused() {
    for mode in 0..4 {
        for queued in [false, true] {
            assert!(unchanged(mode, true, queued).unwrap_err().contains("E0175"));
        }
    }
}
