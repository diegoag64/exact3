//! A view is lit when its game asks: a session attaches the view a game's
//! producers asked for as lit with a linear scene, and every other view unlit,
//! whatever its renderer can draw.
use exact_game_asset::Shelf;
use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_session::{Origin, Renderer, Seed, Session};

struct Still;
impl Game for Still {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}

/// Whether each of views 0 and 1, attached under `producers`, is lit.
fn attached(producers: fn(&mut Renderer)) -> [bool; 2] {
    let mut s = Session::new(1, 1);
    s.make(|| {
        Ok(Origin::of::<Still>(
            Identity::default(),
            data::encode(&()),
            1,
            producers,
        ))
    })
    .unwrap();
    [0, 1].map(|id| {
        s.attach(ViewId(id), [64.0, 48.0], 1.0).unwrap();
        s.view(ViewId(id)).unwrap().linear_scene()
    })
}

fn lit_post(r: &mut Renderer) {
    r.add(exact_game_post::Post::builtins().lit());
}

#[test]
fn a_lit_renderer_attaches_an_unlit_view_when_not_asked() {
    assert_eq!(
        attached(lit_post),
        [false, false],
        "a view no game asked to be lit was lit"
    );
}

#[test]
fn without_a_lit_post_producer_no_view_is_lit() {
    assert_eq!(attached(|_| {}), [false, false]);
    assert_eq!(
        attached(|r| r.add(exact_game_post::Post::builtins())),
        [false, false]
    );
}

fn view_zero_lit(r: &mut Renderer) {
    lit_post(r);
    r.light(ViewId(0));
}

#[test]
fn a_view_its_game_asks_for_is_lit_beside_one_it_does_not() {
    assert_eq!(attached(view_zero_lit), [true, false]);
}

/// The renderer's capability deciding: every view a lit renderer can draw is asked
/// for, as if being able to draw it lit were the game's asking.
fn every_view_lit(r: &mut Renderer) {
    lit_post(r);
    for id in 0..64 {
        r.light(ViewId(id));
    }
}

#[test]
fn seeded_capability_deciding_is_refused() {
    assert_ne!(attached(every_view_lit), [true, false]);
}

fn made(producers: fn(&mut Renderer)) -> (Session, Result<(), String>) {
    let mut s = Session::new(1, 1);
    let made = s.make(|| {
        Ok(Origin::of::<Still>(
            Identity::default(),
            data::encode(&()),
            1,
            producers,
        ))
    });
    (s, made.map_err(String::from))
}

/// The code of what `producers` makes a session refuse, if it does: at `make`,
/// at attaching view 0, or at a catalogue shelved after it whose producers ask
/// that `late` be lit.
fn refused(producers: fn(&mut Renderer), late: Late) -> Option<String> {
    refused_seeded(producers, late, None)
}

fn refused_seeded(producers: fn(&mut Renderer), late: Late, seed: Option<Seed>) -> Option<String> {
    let (mut s, made) = made(producers);
    s.seed = seed;
    made.and_then(|()| {
        s.attach(ViewId(0), [64.0, 48.0], 1.0)?;
        s.attach(ViewId(1), [64.0, 48.0], 1.0)?;
        s.frame(ViewId(0), 1.0)?;
        shelve(&mut s, late)
    })
    .err()
    .map(|e| e[..5].to_string())
}

/// Shelves a catalogue of one picture, whose producers `add` adds.
fn shelve(s: &mut Session, add: Late) -> Result<(), String> {
    use exact_game_asset::catalogue::{self, Cells, Entry, Place};
    use exact_game_asset::record::Sampling;
    let entry = Entry {
        handle: 1,
        digest: 1,
        group: exact_game_asset::START,
        bytes: 1,
        kind: exact_game_asset::Kind::Picture,
        place: Place::Nearest,
        sampling: Sampling::Nearest,
        border: 0,
        layer: 0,
        origin: [0; 2],
        size: [1; 2],
        cells: Cells::Grid([1; 2]),
        keepers: 0,
    };
    let catalogue = catalogue::write(1, [1, 0], &[entry], &[]);
    s.shelve(catalogue, add, |_, arrival| arrival.step(&mut |_, _, _| {}))
        .map_err(String::from)
}

/// The producers a catalogue shelved after the attach adds.
type Late = fn(&mut Renderer, &Shelf);

fn nothing(_: &mut Renderer, _: &Shelf) {}

#[test]
fn a_lit_view_past_the_ids_a_renderer_keeps_is_refused_where_it_is_asked() {
    let wide: fn(&mut Renderer) = |r| {
        lit_post(r);
        r.light(ViewId(64));
    };
    assert_eq!(refused(wide, nothing).as_deref(), Some("E0177"));
    assert_eq!(refused(view_zero_lit, nothing), None);
}

#[test]
fn a_lit_statement_after_its_view_is_attached_is_refused() {
    assert_eq!(
        refused(view_zero_lit, |r, _| r.light(ViewId(1))).as_deref(),
        Some("E0178")
    );
    // A view not attached may still be asked for, and one detached again.
    assert_eq!(refused(view_zero_lit, |r, _| r.light(ViewId(2))), None);
    let (mut s, made) = made(view_zero_lit);
    made.unwrap();
    s.attach(ViewId(1), [64.0, 48.0], 1.0).unwrap();
    s.detach(ViewId(1)).unwrap();
    shelve(&mut s, |r, _| r.light(ViewId(1))).unwrap();
    s.attach(ViewId(1), [64.0, 48.0], 1.0).unwrap();
    assert!(s.view(ViewId(1)).unwrap().linear_scene());
}

#[test]
fn a_refused_late_statement_is_taken_back() {
    let (mut s, made) = made(view_zero_lit);
    made.unwrap();
    s.attach(ViewId(1), [64.0, 48.0], 1.0).unwrap();
    let late = shelve(&mut s, |r, _| r.light(ViewId(1)));
    assert_eq!(late.err().as_deref().map(|e| &e[..5]), Some("E0178"));
    // The next producers ask for nothing and are refused for nothing.
    let again = shelve(&mut s, nothing);
    assert_ne!(again.err().as_deref().map(|e| &e[..5]), Some("E0178"));
    assert!(!s.view(ViewId(1)).unwrap().linear_scene());
}

#[test]
fn a_view_asked_lit_with_no_lit_post_producer_is_refused_where_it_is_asked() {
    let unposted: fn(&mut Renderer) = |r| r.light(ViewId(0));
    let (s, outcome) = made(unposted);
    assert_eq!(outcome.err().as_deref().map(|e| &e[..5]), Some("E0179"));
    assert!(!s.poisoned(), "a refused statement poisons nothing");
    // With a lit post, a view not attached may be asked for when a shelf is.
    let (mut s, outcome) = made(lit_post);
    outcome.unwrap();
    s.attach(ViewId(1), [64.0, 48.0], 1.0).unwrap();
    shelve(&mut s, |r, _| r.light(ViewId(3))).unwrap();
}

/// The renderer keeps a wide id's refusal to itself, and the session takes a
/// late statement.
#[test]
#[cfg(debug_assertions)]
fn seeded_statement_refusals_dropped_are_refused() {
    use exact_game_render_core::RenderFault;
    let wide: fn(&mut Renderer) = |r| {
        lit_post(r);
        r.inject(RenderFault::UnlitDropped);
        r.light(ViewId(64));
    };
    assert_ne!(refused(wide, nothing).as_deref(), Some("E0177"));
    let late = Some(Seed::LateLitUnchecked);
    assert_ne!(
        refused_seeded(view_zero_lit, |r, _| r.light(ViewId(1)), late).as_deref(),
        Some("E0178")
    );
}

/// A lit view is taken on any renderer, and its frame is what refuses it.
#[test]
#[cfg(debug_assertions)]
fn seeded_lit_post_unchecked_is_refused() {
    use exact_game_render_core::RenderFault;
    let unposted: fn(&mut Renderer) = |r| {
        r.inject(RenderFault::LitPostUnchecked);
        r.light(ViewId(0));
    };
    assert_ne!(refused(unposted, nothing).as_deref(), Some("E0179"));
}
