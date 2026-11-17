//! An input whose turn the engine cannot commit is a refused turn, never a panic: it names
//! its cause, leaves the URL, the slots and the scene as they were, and the next input runs
//! (LLP 1172.005 E12). Found by the hostless walk (LLP 1172.025 A8) on the routed fixture.
use exact_engine_api::*;
use exact_engine_interim::Interim;
use std::path::Path;

fn routed() -> Interim {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/routes");
    Interim::new(&app.join("app.contract"), 3).expect("the routed fixture builds")
}

fn node(engine: &mut Interim, test_id: &str) -> Node {
    match engine.sync(Question::Find {
        test_id: test_id.into(),
    }) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("no node `{test_id}`: {other:?}"),
    }
}

fn press(engine: &mut Interim, test_id: &str) -> Verdict {
    let node = node(engine, test_id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    engine.run()
}

fn texts(engine: &mut Interim, test_id: &str) -> Vec<String> {
    let node = node(engine, test_id);
    match engine.sync(Question::Text { node }) {
        Ok(Answered::Texts(texts)) => texts,
        other => panic!("no text under `{test_id}`: {other:?}"),
    }
}

/// The walk's shortest sequence: `open /items/1; press refused`, whose action pushes
/// `/items/b?unread=1`, a URL with a query parameter no route declares.
#[test]
fn a_pushed_url_the_location_table_refuses_is_a_refused_turn() {
    let mut engine = routed();
    engine.open("/items/1").expect("opens");
    let (url, scene) = (engine.url(), engine.walk().unwrap());
    let turns = engine.turns(0).len();
    assert_eq!(press(&mut engine, "refused"), Verdict::CommitRefused);
    let turn = &engine.turns(0)[turns];
    assert_eq!(
        (turn.verdict, turn.writes.len(), &turn.url),
        (Verdict::CommitRefused, 0, &url)
    );
    let refusal = engine
        .detail(turn.index)
        .and_then(|d| d.refusal.clone())
        .unwrap_or_default();
    for named in ["`/items/b?unread=1`", "route `item`", "unread"] {
        assert!(
            refusal.contains(named),
            "the refusal does not name {named}: {refusal}"
        );
    }
    assert_eq!((engine.url(), engine.walk().unwrap()), (url, scene));
    assert_eq!(press(&mut engine, "increment"), Verdict::Accepted);
    assert_eq!(texts(&mut engine, "count"), ["1"]);
    assert_eq!(press(&mut engine, "next"), Verdict::Accepted);
    assert_eq!(engine.url(), "/items/b?q=second");
}

/// A host's scroll observation resolves to a scroll, run inside the observation's own turn:
/// the container stands at the reported offset, and the turn records the observation.
#[test]
fn a_scroll_observation_moves_its_container_in_its_own_turn() {
    use exact_scene::{Observation, Observed, Phase};
    let source = "component App\n  view\n    scroll overflow=\"auto\" width=64 height=32 testId=\"scroll\"\n      text \"content\" height=128\n";
    let app = std::env::temp_dir().join(format!("exact-interim-scroll-{}", std::process::id()));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let mut engine = Interim::new(&app.join("app.contract"), 7).unwrap();
    std::fs::remove_dir_all(&app).unwrap();
    engine.open("/").unwrap();
    let node = node(&mut engine, "scroll");
    let r = engine.take_revision().unwrap().unwrap();
    engine.acknowledge(Acknowledgement::new(
        7,
        r.header.revision,
        r.header.generation,
    ));
    let generation = r.nodes.iter().find(|n| n.node == node).unwrap().generation;
    let record = Observation {
        session: 7,
        revision: r.header.revision,
        generation: 1,
        node,
        node_generation: generation,
        interaction: 1,
        kind: Observed::Scroll as u32,
        phase: Phase::Changed as u32,
        value_offset: 0,
        value_count: 2,
    };
    assert_eq!(
        engine.post(Event::Observed {
            record,
            value: b"10".to_vec()
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let turns = engine.turns(0);
    assert!(matches!(
        turns.last().unwrap().cause,
        Cause::Event(Event::Observed { .. })
    ));
    let by = Event::Scroll {
        node,
        motion: ScrollMotion::By(0.0),
        position: None,
    };
    assert_eq!(engine.post(by), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let at = engine.turns(0).last().unwrap().cause.clone();
    let Cause::Event(Event::Scroll {
        position: Some(p), ..
    }) = at
    else {
        panic!("{at:?}")
    };
    assert_eq!(p.offset, 10.0);
}

/// A list whose end action removes it: the scroll that reached its end runs the action, and
/// the list is gone when the engine reads it back. The scroll is the turn the action ran in.
#[test]
fn a_scroll_whose_edge_action_removes_its_list_is_a_turn() {
    let source = "component App\n  state shown = true\n  action hide\n    shown = false\n  view\n    column\n      if shown\n        list virtualized=true height=64 width=64 estimated-item-height=32 reach-margin=\"0px\" reachend=hide testId=\"list\"\n          for x in range(8) key=x\n            text `${x}` height=32\n";
    let app = std::env::temp_dir().join(format!("exact-interim-edge-{}", std::process::id()));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let mut engine = Interim::new(&app.join("app.contract"), 7).unwrap();
    std::fs::remove_dir_all(&app).unwrap();
    engine.open("/").unwrap();
    let node = node(&mut engine, "list");
    let scroll = Event::Scroll {
        node,
        motion: ScrollMotion::End,
        position: None,
    };
    assert_eq!(engine.post(scroll), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let find = engine.sync(Question::Find {
        test_id: "list".into(),
    });
    assert!(matches!(find, Ok(Answered::Node(None))), "{find:?}");
}

/// An engine built from an app compiled once gives the turns, their details and the scene
/// an engine built from source gives, input for input.
fn same_as_from_source(built: impl Fn() -> Interim) -> Result<(), String> {
    let mut source = routed();
    let mut compiled = built();
    for engine in [&mut source, &mut compiled] {
        engine.open("/items/1").map_err(|r| r.detail)?;
        for id in ["increment", "refused", "next", "increment"] {
            press(engine, id);
        }
    }
    let details = |e: &Interim| -> Vec<_> {
        (0..e.turns(0).len() as u64)
            .map(|t| e.detail(t).cloned())
            .collect()
    };
    if source.turns(0) != compiled.turns(0) {
        return Err("the turns differ".into());
    }
    if details(&source) != details(&compiled) {
        return Err("the turns' details differ".into());
    }
    match source.walk()? == compiled.walk()? {
        true => Ok(()),
        false => Err("the scenes differ".into()),
    }
}

fn compiled_routed() -> exact_engine_interim::Compiled {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/routes");
    exact_engine_interim::Compiled::new(&app.join("app.contract")).unwrap()
}

#[test]
fn an_engine_from_an_app_compiled_once_is_the_engine_from_its_source() {
    let app = compiled_routed();
    same_as_from_source(|| Interim::compiled(&app, 3).unwrap()).unwrap();
}

/// A constructor that drops the development source map loses each write's source and each
/// turn's detail.
#[test]
fn seeded_a_compiled_engine_without_its_source_map_is_refused() {
    let app = compiled_routed();
    let bare = || {
        // As a host whose registry selects the checked router builds it.
        let router = Some(exact_engine_interim::checked_router as _);
        let links = exact_engine_interim::Links {
            router,
            ..exact_engine_interim::Links::ALL
        };
        let bytes = app.plan().encode();
        let platform = Box::new(Mono);
        Interim::from_plan(
            &bytes,
            3,
            platform,
            exact_engine_interim::DEFAULT_VIEWPORT,
            links,
        )
        .unwrap()
    };
    assert!(same_as_from_source(bare).is_err());
}

struct Mono;
impl Platform for Mono {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        let width = text.chars().count() as f32 * size * 0.6;
        Metrics {
            width,
            height: size,
            baseline: size,
        }
    }
}
