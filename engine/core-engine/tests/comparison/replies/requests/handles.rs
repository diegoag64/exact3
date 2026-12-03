//! What a host can tell of a handle beyond the scenes that hold it (LLP 1190 C10): the
//! references a native host follows, an input that names a node no longer shown, and the
//! node an event captured.
use super::*;

/// A field that shows while the mode is not `empty`, and the count of its edits.
const PRESSED: &str = r#"component App
  state mode = "a"
  state hits = 0
  action set(v: string)
    mode = v
  action hit(v: string)
    hits = hits + 1
  view
    column
      text "set" input=set testId="set"
      text `${hits}` testId="hits"
      if mode != "empty"
        input value="x" input=hit aria-label="go" testId="go"
"#;

fn found<E: Engine + Deadlines>(host: &mut Carrier<E>, name: &str) -> u32 {
    match host.host.engine.sync(Question::Find {
        test_id: name.into(),
    }) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("{name}: {other:?}"),
    }
}

fn generation<E: Engine + Deadlines>(host: &Carrier<E>, node: u32) -> u32 {
    host.host.scene.item(node).unwrap().node.generation
}

/// An input that names a node no longer shown reaches nothing, on each engine. Sent by
/// its handle as a host sends it (`Event::Shown`), the retired pair is dropped,
/// whichever id the field mounted in its place took. Sent by its bare id, as a caller
/// that asked the engine for it sends it, it is refused wherever that id names no node:
/// an engine may give the new field the old id, and the bare id then names that field,
/// which the canonical form reads (`id of`). No count of edits moves.
#[test]
fn an_input_naming_a_retired_handle_reaches_nothing_on_either_engine() {
    let plan = fixture(PRESSED).plan;
    let (a, b) = hosts(&plan, false).unwrap();
    let mut core = Carrier::new(a, Calls::take_calls);
    let mut current = Carrier::new(b, |_| Vec::new());
    fn run<E: Engine + Deadlines>(engine: &str, host: &mut Carrier<E>) {
        step(host, Input::Open("/"));
        let old = found(host, "go");
        let (revision, held) = (host.host.scene.header.revision, generation(host, old));
        step(host, Input::Type("set", "empty"));
        step(host, Input::Type("set", "a"));
        let new = found(host, "go");
        println!(
            "{engine}: {:?} then {:?}",
            (old, held),
            (new, generation(host, new))
        );
        let bare = Event::Text {
            node: old,
            text: "typed".into(),
        };
        let shown = Event::Shown {
            revision,
            generation: held,
            input: Box::new(bare.clone()),
        };
        let mut sent = |event: Event| {
            let verdicts = host.host.send(event);
            host.observe(Outcome::Press(Ok(verdicts)));
            let hits = found(host, "hits");
            let edits = host.host.engine.sync(Question::Text { node: hits });
            assert_eq!(edits, Ok(Answered::Texts(vec!["0".into()])), "{engine}");
            verdicts
        };
        assert_eq!(sent(shown), (Verdict::Queued, Verdict::Dropped), "{engine}");
        if old != new {
            let refused = (Verdict::Queued, Verdict::CommitRefused);
            assert_eq!(sent(bare), refused, "{engine}");
        }
    }
    run("core", &mut core);
    run("current", &mut current);
}

/// `revision` as an engine that numbers its nodes otherwise publishes it: every node's
/// id, and every field that names a node but those of `kept`, read through `ids`.
#[cfg(exact_native)]
fn renumbered(
    revision: &exact_scene::Revision,
    ids: &BTreeMap<u32, u32>,
    kept: &[&str],
) -> exact_scene::Revision {
    let renamed = |value: &mut serde_json::Value| {
        let id = value.as_u64().unwrap() as u32;
        *value = ids.get(&id).copied().unwrap_or(id).into();
    };
    let mut tables = serde_json::to_value(revision).unwrap();
    for (name, rows) in tables.as_object_mut().unwrap() {
        let Some(rows) = rows.as_array_mut() else {
            continue;
        };
        for row in rows {
            if name == "children" {
                renamed(row);
            } else if let Some(record) = row.as_object_mut() {
                for field in ["node", "outlet", "header", "scroll", "owner", "target"] {
                    match record.get_mut(field) {
                        Some(value) if !kept.contains(&field) => renamed(value),
                        _ => {}
                    }
                }
            }
        }
    }
    serde_json::from_value(tables).unwrap()
}

/// A native host follows three references besides a row's own node: a dialog part's
/// owner, an invoker's target and a snap area's owner. Two engines that number two nodes
/// crosswise and publish the same number in such a field name different nodes by it, and
/// their scenes differ; two that publish each its own number for the one node agree.
#[cfg(exact_native)]
#[test]
fn a_reference_a_native_host_follows_is_read_through_its_handle() {
    use exact_scene::{DialogPart, Invocation, SnapArea};
    let plan = fixture(
        "component App\n  view\n    column\n      text \"x\"\n      text \"y\"\n      text \"z\"\n",
    )
    .plan;
    let mut host = hosts(&plan, false).unwrap().0;
    host.engine.open("/").unwrap();
    let first = host.engine.take_revision().unwrap().unwrap();
    let [.., x, y, z] = first.nodes.iter().map(|n| n.node).collect::<Vec<_>>()[..] else {
        panic!("the plan shows three texts");
    };
    let crosswise = BTreeMap::from([(x, y), (y, x)]);
    let read = |revision: &exact_scene::Revision| {
        let mut snapshot = Snapshot::default();
        snapshot.apply(revision).unwrap();
        scene::Scene::read(&snapshot, &mut scene::Identities::default())
    };
    type Row = fn(&mut exact_scene::Revision, u32, u32);
    let rows: [(&str, &str, Row); 3] = [
        ("Invocation", "target", |r, node, to| {
            r.invocations.push(Invocation::new(node, to, 1));
        }),
        ("DialogPart", "owner", |r, node, to| {
            r.dialogparts.push(DialogPart::new(node, to, 1, 0));
        }),
        ("SnapArea", "owner", |r, node, to| {
            r.snapareas.push(SnapArea::new(node, to, 1, 0., 0., 0., 0.));
        }),
    ];
    for (table, field, row) in rows {
        // `z` names `x`.
        let mut one = first.clone();
        row(&mut one, z, x);
        // The other engine numbers `x` and `y` crosswise. Its row holds the same number,
        // which is its `y`.
        let same_number = renumbered(&one, &crosswise, &[field]);
        let differ = read(&one).differences(&read(&same_number));
        println!("{table}.{field}: one number for two nodes: {differ:?}");
        assert!(
            differ.iter().any(|d| d.contains(table)),
            "{table}.{field} names two nodes by one number and the scenes agree: {differ:?}"
        );
        // Its row holds its own number for `x`.
        let same_node = renumbered(&one, &crosswise, &[]);
        let differ = read(&one).differences(&read(&same_node));
        assert_eq!(
            differ,
            Vec::<String>::new(),
            "{table}.{field} names one node"
        );
    }
}

/// A control may name an id no scene has shown, which a host follows to nothing and may
/// keep. Two invokers that name one such id and two that name two ids read apart, as
/// they do to a host that compares their targets, and alike whichever numbers the ids
/// are. A host that kept such a target can tell the node a later scene shows under that
/// id from one shown under another id, with the invokers gone: they read apart too.
#[cfg(exact_native)]
#[test]
fn a_reference_to_an_id_no_scene_has_shown_keeps_an_ordinal_of_its_own() {
    use exact_scene::{Invocation, Revision};
    let plan = fixture(
        "component App\n  view\n    column\n      text \"x\"\n      text \"y\"\n      text \"z\"\n",
    )
    .plan;
    let mut host = hosts(&plan, false).unwrap().0;
    host.engine.open("/").unwrap();
    let first = host.engine.take_revision().unwrap().unwrap();
    let [.., x, y, z] = first.nodes.iter().map(|n| n.node).collect::<Vec<_>>()[..] else {
        panic!("the plan shows three texts");
    };
    // `x` and `y` each invoke a node no scene has shown.
    let naming = |a: u32, b: u32| {
        let mut named = first.clone();
        named.invocations.push(Invocation::new(x, a, 1));
        named.invocations.push(Invocation::new(y, b, 1));
        named
    };
    // A whole scene after `named`, its invokers gone and `z` made again under `id`.
    let then = |named: &Revision, id: u32| {
        let mut next = renumbered(named, &BTreeMap::from([(z, id)]), &["target"]);
        next.invocations.clear();
        next.header.revision += 1;
        [named.clone(), next]
    };
    let last = |revisions: &[Revision]| {
        let (mut snapshot, mut identities) = (Snapshot::default(), scene::Identities::default());
        let read = |revision: &Revision| {
            snapshot.apply(revision).unwrap();
            scene::Scene::read(&snapshot, &mut identities)
        };
        revisions.iter().map(read).last().unwrap()
    };
    let differ = |a: &[Revision], b: &[Revision]| last(a).differences(&last(b));
    let (one, two, other) = (naming(900, 900), naming(900, 901), naming(77, 77));
    let apart = differ(&[one.clone()], &[two]);
    println!("one unseen id against two: {apart:?}");
    assert!(!apart.is_empty(), "one unseen id and two read alike");
    assert_eq!(
        differ(&[one.clone()], &[other.clone()]),
        Vec::<String>::new()
    );
    let apart = differ(&then(&one, 900), &then(&one, 950));
    println!("the id named against another id: {apart:?}");
    assert!(!apart.is_empty(), "the id named and another read alike");
    assert_eq!(
        differ(&then(&one, 900), &then(&other, 77)),
        Vec::<String>::new()
    );
}

/// An id that returns takes a generation above every one it held (LLP 1172.023.000 R2):
/// node 7 at generation 9, removed, and published again at generation 3 is refused, as
/// the pair it held is; at generation 10 it applies.
#[test]
fn an_id_that_returns_takes_a_generation_above_every_one_it_held() {
    use exact_scene::{Header, Node, Removal, Revision, Table};
    let revision = |revision: u64, whole: bool, nodes: &[scene::Handle], gone: &[scene::Handle]| {
        let header = Header {
            session: 1,
            revision,
            base: revision - 1,
            generation: 1,
            whole: whole.into(),
            ..Header::default()
        };
        let node = |&(id, at): &scene::Handle| Node::new(id, at, 0, 0, 0., 0., 0., 0.);
        let removal = |&(id, at): &scene::Handle| {
            Removal::new(u64::from(at) << 32 | u64::from(id), Table::Node as u32)
        };
        Revision {
            header,
            nodes: nodes.iter().map(node).collect(),
            removals: gone.iter().map(removal).collect(),
            ..Revision::default()
        }
    };
    let mut laws = scene::Laws::default();
    for held in [
        revision(1, true, &[(7, 9)], &[]),
        revision(2, false, &[], &[(7, 9)]),
    ] {
        assert_eq!(laws.broken(&held), None);
        laws.apply(&held);
    }
    let broken = |at| laws.broken(&revision(3, false, &[(7, at)], &[]));
    assert_eq!(
        broken(3).as_deref(),
        Some("node 7 returns at generation 3, not above the 9 it held")
    );
    assert!(broken(9).is_some_and(|law| law.contains("was retired")));
    assert_eq!(broken(10), None);
}

/// A journal names the node an event captured, by its pair. One engine remounts a node
/// under its old id and the other under a new one, at generations that happen to match
/// crosswise: an observation each engine's host captured of the first node reads alike
/// after the remount, and an observation of the first node on one and of its replacement
/// on the other reads apart, as a host sent with its node as a revision showed it does.
#[test]
fn a_journal_names_the_node_an_event_captured() {
    use exact_scene::{Observed, Phase};
    let (mut reusing, mut fresh) = (scene::Identities::default(), scene::Identities::default());
    for (ids, scenes) in [
        (&mut reusing, [vec![(7, 2)], vec![], vec![(7, 3)]]),
        (&mut fresh, [vec![(9, 3)], vec![], vec![(10, 2)]]),
    ] {
        scenes.iter().for_each(|scene| ids.show(scene));
    }
    let observed = |ids: &scene::Identities, (node, generation): scene::Handle| {
        let (kind, phase) = (Observed::Scroll as u32, Phase::Changed as u32);
        let record = Observation::new(7, 1, 1, node, generation, 0, kind, phase);
        let mut event = Event::Observed {
            record,
            value: Vec::new(),
        };
        normalize_event(&mut event, ids, &[1]);
        event
    };
    let shown = |ids: &scene::Identities, (node, generation): scene::Handle| {
        let mut event = Event::Shown {
            revision: 1,
            generation,
            input: Box::new(Event::Press { node }),
        };
        normalize_event(&mut event, ids, &[1]);
        event
    };
    type Read = dyn Fn(&scene::Identities, scene::Handle) -> Event;
    let reads: [(&str, &Read); 2] = [("observed", &observed), ("shown", &shown)];
    for (name, read) in reads {
        assert_eq!(
            read(&reusing, (7, 2)),
            read(&fresh, (9, 3)),
            "{name}: each names the first node"
        );
        assert_ne!(
            read(&reusing, (7, 2)),
            read(&fresh, (10, 2)),
            "{name}: one names the first node and one its replacement"
        );
        assert_eq!(
            read(&reusing, (7, 3)),
            read(&fresh, (10, 2)),
            "{name}: each names the replacement"
        );
    }
}
