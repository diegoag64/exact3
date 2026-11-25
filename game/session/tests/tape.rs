//! A session hands each tick it runs to a tape (LLP 1183.008.000 W2): a history recorded
//! through a session that runs four ticks a call is the capsule, byte for byte, of the
//! same session run a tick a call, and a session with no tape presents as before.
mod script;

use exact_game_core::data::refusal::Fragment;
use exact_game_core::{data, Identity, InputEvent, Looks, PointerPhase, Sim};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_replay::{Error, History, Replay};
use exact_game_session::{Entry, Origin, Seed, Session, Tape};
use script::{page, Step, POINTS, SCALE, VIEW};

/// A history, joined to the session's tape.
struct Taped(History);
impl Tape for Taped {
    fn input(&mut self, sim: &mut Sim, event: InputEvent) -> Result<(), Fragment> {
        self.0.input(sim, event).map_err(Error::into_fragment)
    }
    fn before(&mut self, sim: &mut Sim) -> Result<(), Fragment> {
        self.0.before(sim).map_err(Error::into_fragment)
    }
    fn after(&mut self, sim: &mut Sim) -> Result<(), Fragment> {
        self.0.after(sim).map_err(Error::into_fragment)
    }
    fn detach(&mut self, sim: Option<&Sim>) {
        self.0.detach(sim);
    }
    fn attach(&mut self, sim: &Sim) -> Result<(), Fragment> {
        self.0.attach(sim).map_err(Error::into_fragment)
    }
}

fn session(seed: Option<Seed>) -> Result<Session, String> {
    let mut session = Session::new(1, 0);
    session.seed = seed;
    let args = data::encode(&Args::default());
    session.make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))?;
    session.attach(VIEW, POINTS, SCALE)?;
    session.devices(script::bindings())?;
    Ok(session)
}

/// The device script, with three moves more in its contact, one step of it each four
/// ticks, run `each` ticks a call: the capsule the session's history records, its bytes.
fn recorded(each: u64, seed: Option<Seed>) -> Result<Vec<u8>, String> {
    let mut session = session(seed)?;
    let start = |sim: &mut Sim| {
        let history = History::start(sim, None).map_err(Error::into_fragment)?;
        Ok(Box::new(Taped(history)) as Box<dyn Tape>)
    };
    session.tape(start)?;
    let mut steps = script::script();
    for x in [20.0, 30.0, 40.0] {
        steps.push((6, Step::Device(page([x, 4.0], PointerPhase::Move))));
    }
    steps.sort_by_key(|s| s.0);
    for slot in 0..20 {
        for (_, step) in steps.iter().filter(|s| s.0 == slot) {
            match step.clone() {
                Step::Device(event) => session.device(event)?,
                Step::Rebind(bindings) => session.rebind(bindings)?,
            }
        }
        for _ in 0..4 / each {
            session.advance(each)?;
        }
    }
    let tape: Box<dyn std::any::Any> = session.untape().ok_or("no tape")?;
    let mut history = tape.downcast::<Taped>().map_err(|_| "another tape")?.0;
    let capsule = history.capsule().map_err(|e| e.to_string())?;
    let mut replay =
        Replay::open::<Drift>(&capsule, Identity::default()).map_err(|e| e.to_string())?;
    replay
        .step_to(capsule.end_tick())
        .map_err(|e| e.to_string())?;
    if Some(replay.sim().hash()) != session.read(Sim::hash).ok() {
        return Err("the capsule replays to another hash".into());
    }
    Ok(capsule.encode())
}

fn same(seed: Option<Seed>) -> Result<(), String> {
    match recorded(4, seed)? == recorded(1, None)? {
        true => Ok(()),
        false => Err("four ticks a call recorded another capsule".into()),
    }
}

#[test]
fn several_ticks_a_call_record_the_capsule_of_one_tick_a_call() {
    assert_eq!(same(None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_tape_told_once_an_advance_is_refused() {
    let refused = same(Some(Seed::TapeOncePerAdvance)).unwrap_err();
    assert!(refused.contains("E0964"), "{refused}");
}

thread_local! {
    static PRESENTS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// A game that counts its presents.
struct Counted;
impl exact_game_core::Game for Counted {
    type Args = ();
    fn registration() -> exact_game_core::Registration {
        exact_game_core::Registration::new()
    }
    fn setup(_: &mut exact_game_core::World, _: &()) {}
    fn tick(_: &mut exact_game_core::World, _: &exact_game_core::Input, _: &()) {}
    fn present(
        _: &exact_game_core::Read,
        _: &mut exact_game_core::Present,
        _: &exact_game_core::Settings,
    ) {
        PRESENTS.with(|n| n.set(n.get() + 1));
    }
}

/// Presents of an advance of `n` ticks, after one of a tick: the last two, taped or not.
fn presents(taped: bool, n: u64, seed: Option<Seed>) -> u64 {
    let mut session = Session::new(1, 0);
    session.seed = seed;
    let args = data::encode(&());
    let origin = || Ok(Origin::of::<Counted>(Identity::default(), args, 1, |_| {}));
    session.make(origin).unwrap();
    session.attach(VIEW, POINTS, SCALE).unwrap();
    if taped {
        let start = |sim: &mut Sim| {
            let history = History::start(sim, None).map_err(Error::into_fragment)?;
            Ok(Box::new(Taped(history)) as Box<dyn Tape>)
        };
        session.tape(start).unwrap();
    }
    session.advance(1).unwrap();
    let before = PRESENTS.with(|n| n.get());
    session.advance(n).unwrap();
    PRESENTS.with(|n| n.get()) - before
}

fn presented_alike(seed: Option<Seed>) -> Result<(), String> {
    for n in [1, 2, 4] {
        let (untaped, taped) = (presents(false, n, seed), presents(true, n, seed));
        if untaped != taped {
            return Err(format!(
                "advance({n}): {untaped} presents untaped, {taped} taped"
            ));
        }
    }
    Ok(())
}

#[test]
fn a_taped_session_presents_what_an_untaped_one_presents() {
    assert_eq!(presented_alike(None), Ok(()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_present_a_tick_is_refused() {
    assert_eq!(
        presented_alike(Some(Seed::PresentEachTick)),
        Err("advance(4): 2 presents untaped, 4 taped".into())
    );
}

/// The device script run four ticks a call, taped or not: what a reader was delivered,
/// and the session at the end.
fn shown(taped: bool, seed: Option<Seed>) -> Result<(Vec<Entry>, Session), String> {
    let mut session = session(seed)?;
    let reader = session.reader();
    if taped {
        let start = |sim: &mut Sim| {
            let history = History::start(sim, None).map_err(Error::into_fragment)?;
            Ok(Box::new(Taped(history)) as Box<dyn Tape>)
        };
        session.tape(start)?;
    }
    let mut entries = vec![];
    for slot in 0..20 {
        for (_, step) in script::script().iter().filter(|s| s.0 == slot) {
            match step.clone() {
                Step::Device(event) => session.device(event)?,
                Step::Rebind(bindings) => session.rebind(bindings)?,
            }
        }
        session.advance(4)?;
        session.take(&reader, &mut |_, unread| {
            entries.extend_from_slice(unread.entries)
        })?;
    }
    Ok((entries, session))
}

fn looks(s: &Session) -> Result<(&Looks, &Looks), String> {
    let world = s.sim().ok_or("no world")?.looks();
    Ok((world, s.view(VIEW)?.looks()))
}

fn shown_alike(seed: Option<Seed>) -> Result<(), String> {
    let (untaped, taped) = (shown(false, seed)?, shown(true, seed)?);
    if untaped.0.is_empty() {
        return Err("nothing was delivered".into());
    }
    match (untaped.0 == taped.0, looks(&untaped.1)? == looks(&taped.1)?) {
        (true, true) => Ok(()),
        (false, _) => Err("a taped session delivered otherwise".into()),
        (_, false) => Err("a taped session looks otherwise".into()),
    }
}

#[test]
fn a_taped_session_delivers_and_looks_as_an_untaped_one() {
    assert_eq!(shown_alike(None), Ok(()));
}

/// A recording may start while a session holds a move outside the admitted queue.
fn held_start(closes: bool) -> Result<(), String> {
    let mut live = session(None)?;
    live.device(page([1., 0.], PointerPhase::Down))?;
    live.advance(1)?;
    live.device(page([9., 0.], PointerPhase::Move))?;
    live.tape(|sim| {
        Ok(Box::new(Taped(
            History::start(sim, None).map_err(Error::into_fragment)?,
        )))
    })?;
    if closes {
        live.device(page([9., 0.], PointerPhase::Up))?;
    }
    live.advance(1)?;
    let tape: Box<dyn std::any::Any> = live.untape().ok_or("no tape")?;
    let mut history = tape.downcast::<Taped>().map_err(|_| "another tape")?.0;
    let capsule = history.capsule().map_err(|e| e.to_string())?;
    let mut replay =
        Replay::open::<Drift>(&capsule, Identity::default()).map_err(|e| e.to_string())?;
    let mut start = Sim::load::<Drift>(&replay.sim().save()).map_err(|e| e.to_string())?;
    assert_eq!(start.held_moves().len(), 1);
    replay
        .step_to(exact_game_core::Tick(2))
        .map_err(|e| e.to_string())?;
    let replay_save = replay.sim().save();
    let takeover = replay.take_over().map_err(|e| e.to_string())?;
    let (at, steps) = history
        .at(exact_game_core::Tick(2))
        .map_err(|e| e.to_string())?;
    assert_eq!(steps, 1);
    let mut copies = Vec::new();
    for save in [replay_save, takeover.save(), at.save()] {
        let mut copy = session(None)?;
        copy.load(&save)?;
        copy.resume(live.held().to_vec())?;
        assert_eq!(
            copy.hash()?,
            live.hash()?,
            "the restored tick has the live hash"
        );
        copies.push(copy);
    }
    for _ in 0..3 {
        live.advance(1)?;
        for copy in &mut copies {
            copy.advance(1)?;
            assert_eq!(copy.hash()?, live.hash()?, "continuation has the live hash");
        }
    }
    Ok(())
}

#[test]
fn a_replay_and_history_at_consume_the_starting_saves_held_move() {
    assert_eq!(held_start(false), Ok(()));
}

#[test]
fn a_capsule_can_close_a_contact_whose_move_its_starting_save_holds() {
    assert_eq!(held_start(true), Ok(()));
}
