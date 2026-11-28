//! The notes a page is told are those of the world it shows: a note told in a
//! history a load replaced, and not yet taken, is not forwarded with the loaded
//! world's publications.

mod support;

use exact_game_core::{data, Cue, Inbound, InputEvent, InputKind, Player};
use exact_game_plant_life::host::{self, Told};
use exact_game_plant_life::*;
use exact_game_session::Entry;
use exact_game_web::{HostRecord, Session};

/// A page's session of the drawn garden, a note told in it and not yet taken, and,
/// if `load`, the world replaced by a load of its own save; with the page's notes
/// and a reader made beside them.
fn session(load: bool) -> (Session, Told, exact_game_session::Reader) {
    let mut s = Session::new(0, 1);
    s.shared()
        .install_look_rows(support::look_rows())
        .expect("the look rows are installed before the garden");
    s.bytes = data::encode(&Args::default());
    s.bytes.extend_from_slice(&SEED.to_le_bytes());
    assert_eq!(s.make::<Drawn>(), 0, "{}", s.message);
    let mut told = Told::new(&mut s, false);
    told.attach(&mut s);
    assert_eq!(told.take(&mut s), 0);
    let reader = s.reader();
    let saved = {
        assert_eq!(s.save(), 0);
        s.output.clone()
    };
    let event = InputEvent {
        at: exact_game_core::Tick(s.next_tick()),
        player: Player(0),
        kind: InputKind::Message(Inbound {
            topic: COMMAND.into(),
            payload: data::encode(&Command::Buy(0)),
        }),
    };
    s.bytes = data::encode(&event);
    assert_eq!(s.input(), 0, "{}", s.message);
    assert_eq!(s.advance(1), 0, "{}", s.message);
    if load {
        s.bytes = saved;
        assert_eq!(s.load(), 0, "{}", s.message);
    }
    (s, told, reader)
}

/// The notes a page's take forwards.
fn notes(s: &mut Session, told: &mut Told) -> usize {
    assert_eq!(told.take(s), 0, "{}", s.message);
    if s.output.is_empty() {
        return 0;
    }
    let rows: Vec<HostRecord> = data::decode(&s.output).expect("the bridge's rows");
    rows.iter().filter(|r| r.kind == 1).count()
}

#[test]
fn a_page_is_told_a_note_of_the_world_it_shows_and_none_of_one_replaced() {
    let (mut s, mut told, _) = session(false);
    assert_eq!(notes(&mut s, &mut told), 1, "the note of the world shown");
    let (mut s, mut told, _) = session(true);
    assert_eq!(notes(&mut s, &mut told), 0, "a note of a replaced history");
}

type Pick = for<'a> fn(&'a Entry, u64) -> Option<&'a Cue>;

/// The notes `pick` takes from what a reader has not read: after a load, and
/// without one.
fn picked(pick: Pick) -> [usize; 2] {
    [true, false].map(|load| {
        let (mut s, _, reader) = session(load);
        let mut n = 0;
        s.take(&reader, &mut |_, unread| {
            let notes = unread
                .entries
                .iter()
                .filter_map(|e| pick(e, unread.history));
            n = notes.count();
        });
        n
    })
}

#[test]
fn a_note_is_taken_in_the_history_it_was_told_in() {
    assert_eq!(picked(host::note), [0, 1]);
}

/// Every note kept, whatever history told it.
fn any_history(entry: &Entry, _: u64) -> Option<&Cue> {
    match entry {
        Entry::Out {
            out: exact_game_core::Outbound::Cue(cue),
            ..
        } if cue.key.kind == NOTE.id => Some(cue),
        _ => None,
    }
}

#[test]
fn seeded_note_of_a_replaced_history_is_refused() {
    assert_ne!(picked(any_history), [0, 1]);
}
