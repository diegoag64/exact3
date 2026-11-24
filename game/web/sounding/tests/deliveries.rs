//! A delivery is kept until every reader of the session has read it: a reader that
//! reads late, after two advances, after loads, or after a rewind and a restore,
//! reads each delivery once and in order, as a reader that read after every call,
//! each tagged with its history and each load marked. One that leaves more than
//! `KEPT` unread reads, at once, how many it lost and everything kept. A reader is
//! its session's: another session refuses it.
use exact_game_audio::PLAY;
use exact_game_core::{data, Outbound};
use exact_game_web::{Entry, Reader, Session, KEPT};
use exact_game_web_sound::Sound;
use exact_game_web_sounding::{sounds, Args, Sounding, FLASH};

fn made() -> Session {
    let mut session = Session::new(1, 1);
    session.bytes = data::encode(&Args {
        bodies: 64,
        ..Args::default()
    });
    session.bytes.extend(exact_game_drift::SEED.to_le_bytes());
    assert_eq!(session.make::<Sounding>(), 0, "{}", session.message);
    session
}

/// What one reader read, in order, and how many deliveries it lost.
#[derive(Default, PartialEq, Debug)]
struct Read(Vec<Entry>, u64);

fn read(session: &mut Session, reader: &Reader, into: &mut Read) {
    let code = session.take(reader, &mut |_, u| {
        into.0.extend(u.entries.iter().cloned());
        into.1 += u.lost;
    });
    assert_eq!(code, 0, "{}", session.message);
}

/// What was read, in short: each blip, flash and play by its history and tick, and
/// each load's replacement.
fn shape(read: &Read) -> Vec<(&'static str, u64, u64)> {
    let mut shape = vec![];
    for e in &read.0 {
        match e {
            Entry::Replaced { old, new } => shape.push(("replaced", *old, *new)),
            Entry::Out { history, out } => {
                let (what, tick) = match out {
                    Outbound::Message(m) if m.topic == "blip" => ("blip", m.tick.0),
                    Outbound::Cue(c) if c.key.kind == FLASH.id => ("flash", c.key.tick.0),
                    Outbound::Cue(c) if c.key.kind == PLAY.id => ("play", c.key.tick.0),
                    _ => continue,
                };
                shape.push((what, *history, tick));
            }
        }
    }
    shape
}

/// A call on the session, with the save it may make or load.
type Call = dyn Fn(&mut Session, &mut Vec<u8>);

/// A schedule of calls; after each, the eager reader reads and the late one does not.
/// The late one reads once at the end. Both read each delivery once, in order.
fn schedule(seed: Option<u8>, calls: &[&Call]) -> Result<Read, String> {
    let mut session = made();
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        use exact_game_web::DeliverySeed::*;
        session.seed_delivery([SingleSlot, QuietLoad, Retag][seed as usize]);
    }
    let _ = seed;
    let (eager, late) = (session.reader(), session.reader());
    let (mut early, mut later, mut save) = (Read::default(), Read::default(), vec![]);
    for call in calls {
        call(&mut session, &mut save);
        read(&mut session, &eager, &mut early);
    }
    read(&mut session, &late, &mut later);
    if later != early {
        return Err(format!(
            "the late reader reads every delivery once, in order: {:?}, against {:?} read \
             after each call",
            shape(&later),
            shape(&early)
        ));
    }
    Ok(later)
}

fn advance(n: u64) -> impl Fn(&mut Session, &mut Vec<u8>) {
    move |s, _| assert_eq!(s.advance(n), 0, "{}", s.message)
}
fn save(s: &mut Session, saved: &mut Vec<u8>) {
    assert_eq!(s.save(), 0, "{}", s.message);
    saved.clone_from(&s.output);
}
fn load(s: &mut Session, saved: &mut Vec<u8>) {
    s.bytes.clone_from(saved);
    assert_eq!(s.load(), 0, "{}", s.message);
}
fn hold(s: &mut Session, _: &mut Vec<u8>) {
    assert_eq!(s.hold(), 0);
}
fn rewind(s: &mut Session, _: &mut Vec<u8>) {
    assert_eq!(s.rewind(), 0);
    assert_eq!(s.advance(0), 0, "{}", s.message);
}
fn confirm(s: &mut Session, _: &mut Vec<u8>) {
    assert_eq!(s.confirm(), 0);
}

fn two_advances(seed: Option<u8>) -> Result<Read, String> {
    schedule(seed, &[&advance(31), &advance(1)])
}
fn an_advance_then_a_load(seed: Option<u8>) -> Result<Read, String> {
    schedule(seed, &[&save, &advance(31), &load, &advance(2)])
}
fn a_rewind_then_a_restore(seed: Option<u8>) -> Result<Read, String> {
    let calls: [&Call; 6] = [
        &advance(29),
        &hold,
        &advance(3),
        &rewind,
        &advance(3),
        &confirm,
    ];
    schedule(seed, &calls)
}

/// History 0 advances to tick 31; a load begins history 1 at tick 0, which advances
/// two ticks; a load with nothing to deliver begins history 2.
const TWO_LOADS: &[(&str, u64, u64)] = &[
    ("play", 0, 0),
    ("blip", 0, 30),
    ("play", 0, 30),
    ("flash", 0, 30),
    ("replaced", 0, 1),
    ("play", 1, 0),
    ("replaced", 1, 2),
];

/// Two loads between reads, the second delivering nothing: what the late reader
/// reads, against [`TWO_LOADS`].
fn two_loads(seed: Option<u8>) -> Result<(), String> {
    let calls: [&Call; 5] = [&save, &advance(31), &load, &advance(2), &load];
    let read = schedule(seed, &calls)?;
    if shape(&read) != TWO_LOADS {
        return Err(format!(
            "every load reaches the reader, with each history's deliveries: {:?}",
            shape(&read)
        ));
    }
    Ok(())
}

#[test]
fn a_late_reader_reads_each_delivery_once_in_order() {
    // Tick 30 leaves a blip, a flash and a play, once, whatever the schedule.
    // Tick 0 leaves a click as well; the loaded world, back at tick 0, leaves it again.
    let once = [
        ("play", 0, 0),
        ("blip", 0, 30),
        ("play", 0, 30),
        ("flash", 0, 30),
    ];
    assert_eq!(shape(&two_advances(None).unwrap()), once);
    let loaded = an_advance_then_a_load(None).unwrap();
    assert_eq!(shape(&loaded), [&once[..], &TWO_LOADS[4..6]].concat());
    assert_eq!(shape(&a_rewind_then_a_restore(None).unwrap()), once);
    two_loads(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_single_slot_is_refused() {
    for (name, run) in [
        (
            "two advances",
            two_advances as fn(Option<u8>) -> Result<Read, String>,
        ),
        ("an advance then a load", an_advance_then_a_load),
        ("a rewind then a restore", a_rewind_then_a_restore),
    ] {
        let found = run(Some(0)).expect_err("the check passed a seeded failure");
        println!("refused ({name}): {found}");
        assert!(found.contains("once, in order"), "{found}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_quiet_load_and_a_retagged_history_are_refused() {
    for (name, seed) in [("a load leaves no mark", 1), ("one history", 2)] {
        let found = two_loads(Some(seed)).expect_err("the check passed a seeded failure");
        println!("refused ({name}): {found}");
        let what = ["every load reaches the reader", "once, in order"];
        assert!(what.iter().any(|w| found.contains(w)), "{found}");
    }
}

/// The sound reads late as well: the play of tick 30, read after two advances, is sent.
#[test]
fn the_sound_reading_late_sends_the_play() {
    let mut session = made();
    let mut sound = Sound::new(&sounds(), session.reader());
    sound.open(48_000);
    assert_eq!(exact_game_web_sound::take_from(&mut sound, &mut session), 0);
    assert_eq!(session.advance(31), 0);
    assert_eq!(session.advance(1), 0);
    assert_eq!(exact_game_web_sound::take_from(&mut sound, &mut session), 0);
    let at_30 = sound.ledger.keys().iter().filter(|k| k.tick.0 == 30);
    assert_eq!(at_30.count(), 1, "the play of tick 30 is sent once");
}

/// The sound keys its stream by history: read after two loads, it drops the plays
/// of the two histories replaced, and begins the stream again.
#[test]
fn the_sound_drops_what_replaced_histories_played() {
    let (mut session, mut saved) = (made(), vec![]);
    let mut sound = Sound::new(&sounds(), session.reader());
    sound.open(48_000);
    assert_eq!(exact_game_web_sound::take_from(&mut sound, &mut session), 0);
    for call in [&save, &advance(31), &load, &advance(2), &load] as [&Call; 5] {
        call(&mut session, &mut saved);
    }
    assert_eq!(exact_game_web_sound::take_from(&mut sound, &mut session), 0);
    // Plays sent, histories begun, plays dropped: tick 0 and 30 of history 0, tick 0 of 1.
    assert_eq!(sound.counts[..3], [0, 2, 3]);
}

/// After `KEPT + 3` deliveries unread, one read hands the late reader how many it
/// lost and every delivery kept, exactly what the eager reader read of them. Then
/// it reads on: at once, nothing; after an advance, that advance's delivery.
fn behind(seed: bool, between: bool) -> Result<(), String> {
    let mut session = made();
    #[cfg(debug_assertions)]
    if seed {
        session.seed_delivery(exact_game_web::DeliverySeed::LostOnly);
    }
    let _ = seed;
    let (eager, late) = (session.reader(), session.reader());
    let mut each = vec![];
    for _ in 0..KEPT + 3 {
        assert_eq!(session.advance(10), 0);
        let mut one = Read::default();
        read(&mut session, &eager, &mut one);
        each.push(one.0);
    }
    let mut later = Read::default();
    read(&mut session, &late, &mut later);
    let kept: Vec<Entry> = each[3..].concat();
    if later != Read(kept, 3) {
        return Err(format!(
            "one read says 3 deliveries were lost and hands all {} entries kept: it lost {} \
             and read {}",
            each[3..].concat().len(),
            later.1,
            later.0.len()
        ));
    }
    let mut again = Read::default();
    if between {
        assert_eq!(session.advance(10), 0);
        let mut one = Read::default();
        read(&mut session, &eager, &mut one);
        each.push(one.0);
    }
    read(&mut session, &late, &mut again);
    let expected = Read(
        if between {
            each[KEPT as usize + 3].clone()
        } else {
            vec![]
        },
        0,
    );
    if again != expected {
        return Err(format!("the late reader reads on: {again:?}"));
    }
    Ok(())
}

#[test]
fn a_reader_past_the_bound_reads_what_it_lost_and_what_is_kept() {
    behind(false, false).unwrap();
    behind(false, true).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_loss_that_hands_nothing_kept_is_refused() {
    for between in [false, true] {
        let found = behind(true, between).expect_err("the check passed a seeded failure");
        println!("refused (advance between: {between}): {found}");
        assert!(found.contains("hands all"), "{found}");
    }
}

/// A reader another session made is refused, naming the fix, and reads nothing of
/// this session's: the reader there is with the same index (`index` 0), or past
/// this session's readers (`index` 2). The session is not poisoned.
fn foreign(seed: bool, index: usize) -> Result<(), String> {
    let (mut a, mut b) = (made(), made());
    #[cfg(debug_assertions)]
    if seed {
        b.seed_delivery(exact_game_web::DeliverySeed::Unowned);
    }
    let _ = seed;
    let theirs: Vec<Reader> = (0..=index).map(|_| a.reader()).collect();
    let mine = b.reader();
    assert_eq!(b.advance(31), 0);
    let code = b.take(&theirs[index], &mut |_, _| ());
    let message = b.message.clone();
    if code != 1 || !message.contains("made by another session") || b.panicked() {
        return Err(format!(
            "a reader another session made is refused (1, the session whole): {code}, \
             poisoned {}, {message:?}",
            b.panicked()
        ));
    }
    let mut mine_read = Read::default();
    read(&mut b, &mine, &mut mine_read);
    if !shape(&mine_read).contains(&("blip", 0, 30)) {
        return Err(format!(
            "this session's reader reads its own: {:?}",
            shape(&mine_read)
        ));
    }
    Ok(())
}

#[test]
fn a_reader_of_another_session_is_refused() {
    foreign(false, 0).unwrap();
    foreign(false, 2).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_reader_known_by_index_alone_is_refused() {
    for index in [0, 2] {
        let found = foreign(true, index).expect_err("the check passed a seeded failure");
        println!("refused (index {index}): {found}");
        assert!(found.contains("another session made is refused"), "{found}");
    }
}
