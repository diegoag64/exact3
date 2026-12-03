//! The classifier's seeds.
use super::*;

/// Two fields in one view, which both take input.
fn two_fields() -> Plan {
    without_styles(
        contract::compile(
            r#"routes nav
  home "/"
component App
  state a = "a"
  action edit(value: string)
    a = value
  view
    view navigationBack="back"
      view navigationKey=`${top(nav).id}`
        input value=a input=edit aria-label="first" testId="a"
        input value="b" aria-label="second" testId="b"
"#,
        )
        .unwrap(),
    )
}

/// Each seed mutates one host's observation of a real pair before classification; the
/// classifier names the field and classes the run `other`.
#[test]
fn seeded_classifier_refuses_each_difference() {
    let plan = two_fields();
    let (mut core, mut interim) = pair(&plan, false).unwrap();
    let (a, b) = (core.engine.open("/"), interim.engine.open("/"));
    assert_eq!(a.map_err(|e| e.reason), b.map_err(|e| e.reason));
    let mut published = [false; 2];
    for (seen, host_receipt) in published
        .iter_mut()
        .zip([core.receive(), interim.receive()])
    {
        *seen = host_receipt == Ok(Some(Verdict::Accepted));
    }
    assert_eq!(published, [true, true]);
    let fresh = |core: &mut Host<CoreEngine>, interim: &mut Host<Interim>| {
        let (mut a, mut b) = (observe(core, true), observe(interim, true));
        a.handlers = probe(|| hosts(&plan, false).ok().map(|h| h.0));
        b.handlers = probe(|| hosts(&plan, false).ok().map(|h| h.1));
        (a, b)
    };
    let (control, reference) = fresh(&mut core, &mut interim);
    let unmodified = classify::classify(&control, &reference);
    assert_eq!(unmodified.other, None, "the pair agrees before a seed");
    assert!(control.finds.contains_key("a") && control.finds.contains_key("b"));
    assert_eq!(control.controls.len(), 2, "both fields take input");
    // Start with the same observed frame in both hosts and alter only its x coordinate:
    // both neighbours of an off-grid coordinate, distinct grid points, and an off-grid core.
    assert!(control.scene.measured() >= 2);
    for (a, b, changed_text, want) in [
        (1., 1. + 0.25 / 64., false, 1),
        (1. + 1. / 64., 1. + 0.25 / 64., false, 1),
        (1., 1. + 1. / 64., false, 2),
        (1., 1. + 2. / 64., false, 2),
        (10., 11., false, 2),
        (1. + 0.5 / 64., 1. + 1.5 / 64., false, 2),
        (1., 1. + 1. / 64., true, 2),
    ] {
        let (mut core, mut interim) = fresh(&mut core, &mut interim);
        let key = core
            .scene
            .geometry
            .keys()
            .find(|(_, field)| field == "x")
            .unwrap()
            .clone();
        core.scene.geometry.insert(key.clone(), a.into());
        interim.scene.geometry.insert(key, b.into());
        if changed_text {
            let field = core
                .scene
                .properties
                .keys()
                .find(|(_, field)| field == "Label")
                .unwrap()
                .clone();
            core.scene.properties.insert(field, "changed text".into());
        }
        let d = classify::classify(&core, &interim);
        let run = Run {
            geometry: d.geometry,
            summed: d.summed,
            other: d.other,
            ..Default::default()
        };
        println!(
            "coordinate seed {a} against {b}, changed text {changed_text}: {:?} {:?}",
            run.geometry, run.other
        );
        assert_eq!(
            run.class(),
            want,
            "core {a}, interim {b}, changed text {changed_text}"
        );
    }
    let mut left = core.engine.turns(0);
    let right = interim.engine.turns(0);
    assert_eq!(left, right);
    left.last_mut().unwrap().verdict = Verdict::CommitRefused;
    let mut found = classify::Difference::default();
    found.coordinate(|| "width".into(), 1., 1. + 0.25 / 64.);
    let mut run = Run {
        geometry: found.geometry.clone(),
        ..Default::default()
    };
    run.journal("changed turn", left, right, &mut found);
    assert_eq!(run.class(), 2);
    assert!(run.other.unwrap().contains("turn journal"));
    let node = |name: &str| control.finds[name];
    let property = |o: &classify::Observation, node: u32, name: &str| {
        o.scene
            .properties
            .keys()
            .find(|(n, p)| *n == node && p.starts_with(name))
            .cloned()
            .unwrap_or_else(|| panic!("{name} on node {node}"))
    };
    type Seed = Box<dyn Fn(&mut classify::Observation, &classify::Observation)>;
    let seeds: Vec<(&str, &str, Seed)> = vec![
        ("label", "Label", {
            let key = property(&control, node("a"), "Label");
            Box::new(move |o, _| {
                o.scene.properties.insert(key.clone(), "seeded".into());
            })
        }),
        ("flag", "flags", {
            let key = property(&control, node("a"), "flags");
            Box::new(move |o, _| {
                let flags = o.scene.properties[&key].as_u64().unwrap();
                o.scene.properties.insert(key.clone(), (flags ^ 1).into());
            })
        }),
        ("entry", "Entry", {
            let key = property(&control, 0, "Entry");
            Box::new(move |o, _| {
                o.scene.properties.insert(key.clone(), "seeded".into());
            })
        }),
        (
            "swapped test identifiers",
            "Find",
            Box::new(|o, _| {
                let (a, b) = (o.finds["a"], o.finds["b"]);
                o.finds.insert("a".into(), b);
                o.finds.insert("b".into(), a);
            }),
        ),
        ("handler moved to a sibling", "handler probe", {
            let (a, b) = (node("a"), node("b"));
            Box::new(move |o, _| {
                let moved = o.handlers.remove(&(a, "text")).unwrap();
                let sibling = o.handlers.insert((b, "text"), moved).unwrap();
                o.handlers.insert((a, "text"), sibling);
            })
        }),
        ("a control only one host has", "control", {
            let a = node("a");
            Box::new(move |o, _| {
                o.controls.remove(&a);
            })
        }),
        (
            "one side publishing nothing",
            "publication",
            Box::new(|o, _| o.published = false),
        ),
        (
            "a node count alone",
            "node count",
            Box::new(|o, _| o.scene.count += 1),
        ),
    ];
    for (seed, field, mutate) in seeds {
        let (mut seeded, reference) = fresh(&mut core, &mut interim);
        mutate(&mut seeded, &reference);
        let found = classify::classify(&seeded, &reference);
        let other = found
            .other
            .unwrap_or_else(|| panic!("seed {seed} classed {:?}", found.geometry));
        assert!(other.contains(field), "seed {seed}: {other}");
        println!("seed {seed} refused: {other}");
    }
}

/// One host's first scene with `change` made to the revision that carries it. The nodes
/// are numbered as the engine published them, so a change to their order is seen.
fn seen<E: Engine + Deadlines>(
    mut host: Host<E>,
    change: impl Fn(&mut exact_scene::Revision, [usize; 2]),
) -> classify::Observation {
    host.engine.open("/").unwrap();
    let mut revision = host.engine.take_revision().unwrap().unwrap();
    let mut published = Snapshot::default();
    published.apply(&revision).unwrap();
    scene::Scene::read(&published, &mut host.identities);
    let mut row = |name: &str| {
        let find = Question::Find {
            test_id: name.into(),
        };
        let Ok(Answered::Node(Some(node))) = host.engine.sync(find) else {
            panic!("no field {name}");
        };
        revision.nodes.iter().position(|n| n.node == node).unwrap()
    };
    let fields = [row("a"), row("b")];
    change(&mut revision, fields);
    host.apply(&revision).unwrap();
    observe(&mut host, true)
}

/// What a tap selects, seeded. Both scenes are the core's own, so they agree to the bit
/// before a seed; each seed changes the revision one host or both are given, or (the
/// first and the last) what one host answers a hit from while it publishes the scene
/// unchanged. Field `a` stands at the origin, 96 points wide, with `b` 40 points below.
#[test]
fn a_tap_that_selects_unlike_is_classed_by_the_edge_that_explains_it() {
    use exact_scene::Revision;
    let plan = two_fields();
    let host = || hosts(&plan, false).unwrap().0;
    // The two fields apart, on frames the seeds can name.
    let apart = |r: &mut Revision, [a, b]: [usize; 2], height: f32| {
        (r.nodes[a].x, r.nodes[a].y) = (0., 0.);
        (r.nodes[a].width, r.nodes[a].height) = (96., height);
        (r.nodes[b].x, r.nodes[b].y) = (0., 40.);
        (r.nodes[b].width, r.nodes[b].height) = (96., 20.);
    };
    let plain = |r: &mut Revision, fields| apart(r, fields, 20.);
    let (control, reference) = (seen(host(), plain), seen(host(), plain));
    let (a, b) = (control.finds["a"], control.finds["b"]);
    assert_eq!(control.controls[&a], [0., 0., 96., 20.], "field a's frame");
    assert_eq!(control.controls[&b], [0., 40., 96., 20.], "field b's frame");
    let agreed = classify::classify(&control, &reference);
    assert_eq!(agreed.every, [], "the pair agrees before a seed");
    let class = |d: &classify::Difference| {
        let run = Run {
            geometry: d.geometry.clone(),
            summed: d.summed.clone(),
            other: d.other.clone(),
            ..Default::default()
        };
        run.class()
    };
    let entries = |d: &classify::Difference, kind: &str| -> Vec<String> {
        let of_kind = d.every.iter().filter(|(k, _)| *k == kind);
        of_kind.map(|(_, detail)| detail.clone()).collect()
    };
    // Whether a tap at `at` is among the points of an entry of `kind` that ends with
    // the two selections and their reason.
    let tapped = |d: &classify::Difference, kind: &str, at: (f32, f32), ends: &str| {
        let point = format!("{at:?} ");
        entries(d, kind).iter().any(|detail| {
            let points = detail.strip_prefix("hit: at ");
            let points = points.and_then(|rest| rest.strip_suffix(&ends[1..]));
            points.is_some_and(|points| points.contains(&point))
        })
    };

    // An unrelated frame difference within the unit, and a host that answers a tap on
    // field `b` from a scene that holds it 100 points lower than the one it publishes.
    // No published edge lies about the points where the answers differ.
    let wide = |r: &mut Revision, fields: [usize; 2]| {
        plain(r, fields);
        r.nodes[fields[0]].width = 96. - 0.25 / 64.;
    };
    let lower = |r: &mut Revision, fields: [usize; 2]| {
        wide(r, fields);
        r.nodes[fields[1]].y = 140.;
    };
    let mut seeded = seen(host(), wide);
    seeded.asked = seen(host(), lower).asked;
    let d = classify::classify(&control, &seeded);
    println!(
        "seed an unexplained hit beside a unit difference: {:?}",
        d.other
    );
    assert!(
        d.geometry.as_deref().is_some_and(|g| g.contains("width")),
        "the unrelated difference is within the unit: {:?}",
        d.geometry
    );
    let unexplained =
        format!(" core selects {b}, interim 0, and no edge of either node lies between");
    assert!(
        tapped(&d, "other", (48., 50.), &unexplained) && class(&d) == 2,
        "a tap that differs beside an unrelated frame difference: {:?}",
        d.every
    );
    assert!(
        d.every
            .iter()
            .all(|(kind, detail)| *kind == "geometry" || detail.starts_with("hit: ")),
        "nothing but the hit differs past the unit: {:?}",
        d.every
    );

    // Bottom edges at 19.203125 and 19.2, which snap to one value: the strip between
    // them is asked, and the tap that selects unlike there is recorded within the unit.
    let core_edge = |r: &mut Revision, fields| apart(r, fields, 19.203125);
    let interim_edge = |r: &mut Revision, fields| apart(r, fields, 19.2);
    let d = classify::classify(&seen(host(), core_edge), &seen(host(), interim_edge));
    println!(
        "seed a strip between edges that snap alike: {:?}",
        entries(&d, "unit hit")
    );
    let strip = format!(
        " core selects {a}, interim 0, between node {a}'s bottom edges, core 19.203125 and interim 19.2, within the unit"
    );
    assert!(
        tapped(&d, "unit hit", (48., 19.201563), &strip),
        "the strip between 19.2 and 19.203125 is asked: {:?}",
        d.every
    );
    assert_eq!((class(&d), &d.other), (1, &None), "{:?}", d.every);
    assert!(
        d.hits
            .iter()
            .flat_map(|hit| &hit.at)
            .all(|at| at.1 >= 19.2 && at.1 < 19.203125),
        "every tap that differs lies in the strip: {:?}",
        d.hits
    );

    // The interval between the two positions of an edge is half-open, as a hit region
    // is: the lesser position is in it and the greater is not. Bottom edges at
    // 19.203125 and half a unit less: a point about a control is asked half a unit from
    // each edge's nearest unit, which is here the lesser position itself. The core's
    // region holds that point, the other's ends at it, and the edge explains the tap.
    let lesser = 19.203125 - 1. / 128.;
    let half_edge = |r: &mut Revision, fields| apart(r, fields, lesser);
    let d = classify::classify(&seen(host(), core_edge), &seen(host(), half_edge));
    let on_lesser = format!(
        " core selects {a}, interim 0, between node {a}'s bottom edges, core 19.203125 and interim {lesser:?}, within the unit"
    );
    assert!(
        tapped(&d, "unit hit", (48., lesser), &on_lesser),
        "a tap on the lesser position is explained: {:?}",
        d.every
    );
    assert_eq!((class(&d), &d.other), (1, &None), "{:?}", d.every);
    // At the greater position neither region holds the point, so the edge decides
    // nothing there. Field `b` is moved beside the point so that its centre, which is
    // asked, lies on the greater position, and the core's host answers a tap from a
    // taller `a` than it publishes: it selects `a` there, and no edge explains that.
    let beside = |r: &mut Revision, fields: [usize; 2], height: f32| {
        apart(r, fields, height);
        (r.nodes[fields[1]].x, r.nodes[fields[1]].y) = (48., 19.203125 - 10.);
    };
    let published = |r: &mut Revision, fields| beside(r, fields, 19.203125);
    let taller = |r: &mut Revision, fields| beside(r, fields, 30.);
    let shorter = |r: &mut Revision, fields| beside(r, fields, 19.2);
    let mut seeded = seen(host(), published);
    seeded.asked = seen(host(), taller).asked;
    let d = classify::classify(&seeded, &seen(host(), shorter));
    let on_greater =
        format!(" core selects {a}, interim 0, and no edge of either node lies between");
    let at = (48. - 1. / 128., 19.203125);
    assert!(
        tapped(&d, "other", at, &on_greater) && class(&d) == 2,
        "a tap on the greater position is explained by no edge: {:?}",
        d.every
    );
    assert!(
        tapped(&d, "unit hit", (24., 19.201563), &strip),
        "the strip below the greater position is still explained: {:?}",
        d.every
    );

    // The same edge one point lower in the core: its coordinate is out of the unit
    // class, and the tap between the two positions differs with it.
    let moved = |r: &mut Revision, fields| apart(r, fields, 20.203125);
    let d = classify::classify(&seen(host(), moved), &seen(host(), interim_edge));
    println!(
        "seed an edge moved out of its class: {:?}",
        entries(&d, "other")
    );
    let past = format!(
        "core selects {a}, interim 0, between node {a}'s bottom edges, core 20.203125 and interim 19.2, which differ"
    );
    assert!(
        entries(&d, "other")
            .iter()
            .any(|detail| detail.starts_with("hit: ") && detail.ends_with(&past)),
        "a tap between edges past the unit: {:?}",
        d.every
    );
    assert!(entries(&d, "unit hit").is_empty() && class(&d) == 2);

    // Two fields on one frame, and one scene that orders them the other way.
    let stacked = |r: &mut Revision, fields: [usize; 2]| {
        plain(r, fields);
        r.nodes[fields[1]].y = 0.;
    };
    let exchanged = |r: &mut Revision, fields: [usize; 2]| {
        stacked(r, fields);
        let ids = fields.map(|row| r.nodes[row].node);
        let at = ids.map(|id| r.children.iter().rposition(|child| *child == id).unwrap());
        r.children.swap(at[0], at[1]);
    };
    let d = classify::classify(&seen(host(), stacked), &seen(host(), exchanged));
    println!(
        "seed equal frames ordered unlike: {:?}",
        entries(&d, "other")
    );
    let ordered =
        format!(" core selects {b}, interim {a}, and no edge of either node lies between");
    assert!(
        tapped(&d, "other", (48., 10.), &ordered) && class(&d) == 2,
        "equal frames ordered unlike: {:?}",
        d.every
    );

    // A host that publishes the agreed scene and answers a tap as if the two fields had
    // exchanged frames: nothing differs but what a tap selects.
    let swapped = |r: &mut Revision, fields: [usize; 2]| {
        plain(r, fields);
        (r.nodes[fields[0]].y, r.nodes[fields[1]].y) = (40., 0.);
    };
    let mut seeded = seen(host(), plain);
    seeded.asked = seen(host(), swapped).asked;
    let d = classify::classify(&seeded, &reference);
    println!(
        "seed a host answering unlike the scene it publishes: {:?}",
        d.other
    );
    let alone = format!(" core selects {b}, interim {a}, and no edge of either node lies between");
    assert!(
        tapped(&d, "other", (48., 10.), &alone) && class(&d) == 2,
        "a host answering unlike the scene it publishes: {:?}",
        d.every
    );
    assert!(
        d.hits.len() == d.every.len() && d.hits.iter().all(|hit| hit.edge.is_none()),
        "nothing differs but what a tap selects: {:?}",
        d.every
    );
}

/// One host's first scene of `plan` with its two fields on one frame, in the order the
/// engine emits them or exchanged, and numbered by this first observation alone. With
/// it, the field a tap on that frame selects, the two fields as the engine names them,
/// and the host.
fn first_seen(
    plan: &Plan,
    exchange: bool,
) -> (
    classify::Observation,
    Option<u32>,
    [u32; 2],
    Host<CoreEngine>,
) {
    use exact_scene::flag::EDITABLE;
    let mut host = hosts(plan, false).unwrap().0;
    host.engine.open("/").unwrap();
    let mut revision = host.engine.take_revision().unwrap().unwrap();
    let rows = |r: &exact_scene::Revision| -> Vec<usize> {
        let field = |row: &usize| r.nodes[*row].flags & EDITABLE != 0;
        (0..r.nodes.len()).filter(field).collect()
    };
    let [a, b] = rows(&revision)[..] else {
        panic!("the plan shows two fields");
    };
    for row in [a, b] {
        let node = &mut revision.nodes[row];
        (node.x, node.y, node.width, node.height) = (0., 0., 96., 20.);
    }
    let ids = [a, b].map(|row| revision.nodes[row].node);
    if exchange {
        let at = ids.map(|id| revision.children.iter().rposition(|c| *c == id).unwrap());
        revision.children.swap(at[0], at[1]);
    }
    host.apply(&revision).unwrap();
    let upper = host.scene.hit(48., 10., &|_| (0., 0.));
    (observe(&mut host, true), upper, ids, host)
}

/// A KNOWN LIMIT of one turn, kept so that its repair has a test to turn over (LLP 1190
/// C10): the scenes of the turn that mounts such siblings read as agreeing, and the next
/// input at a point both reach is answered unlike, which the comparison records. A
/// node's number is its first appearance in each host's scene, so two siblings that
/// overlap exactly and are emitted in unlike order on the first publication take each
/// other's numbers: the upper one is the second that each scene shows, a tap selects
/// that number in both, and the difference in their stacking is never recorded as a
/// tap. Fields that differ in a row read as two fields whose rows are exchanged. Fields
/// alike in every row a scene holds, and unnamed for `Find`, leave nothing recorded,
/// though the two scenes select different fields. The ordering seed of
/// `a_tap_that_selects_unlike_is_classed_by_the_edge_that_explains_it` numbers the nodes
/// before it exchanges them, and is seen. Each assertion here is today's outcome.
#[test]
fn known_limit_siblings_exchanged_on_the_first_publication_are_numbered_crosswise() {
    // Two fields alike in every row: the first takes what is typed, the second holds it.
    let twins = without_styles(
        contract::compile(
            r#"routes nav
  home "/"
component App
  state a = "a"
  action edit(value: string)
    a = value
  view
    view navigationBack="back"
      view navigationKey=`${top(nav).id}`
        input value=a input=edit aria-label="field"
        input value=a aria-label="field"
"#,
        )
        .unwrap(),
    );
    let (straight, upper, fields, mut one) = first_seen(&twins, false);
    let (exchanged, other, _, mut two) = first_seen(&twins, true);
    assert_eq!(
        (upper, other),
        (Some(fields[1]), Some(fields[0])),
        "the two scenes select different fields at one point"
    );
    let d = classify::classify(&straight, &exchanged);
    assert_eq!(d.every, [], "today nothing is recorded");
    assert!(d.hits.is_empty(), "today no tap is recorded: {:?}", d.hits);

    // The limit ends at the next input. Each host presents what it was given, and what
    // it then types at that point reaches opposite fields, of which one alone takes it:
    // one is refused and the other writes, and the comparison's own checkpoint of that
    // turn records it, by the journals and by the scenes that follow.
    let typed = |host: &mut Host<CoreEngine>, node: Option<u32>| {
        let h = host.scene.header;
        host.received.push(h.revision);
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(host.engine.acknowledge(shown), Verdict::Accepted);
        let (node, text) = (node.unwrap(), "typed".into());
        host.send(Event::Text { node, text })
    };
    let sent = (typed(&mut one, upper), typed(&mut two, other));
    let (refused, taken) = (Verdict::CommitRefused, Verdict::Accepted);
    assert_eq!(sent, ((Verdict::Queued, refused), (Verdict::Queued, taken)));
    let mut run = Run::default();
    run.checkpoint("typed", &mut one, &mut two);
    let recorded = |start: &str| {
        let named = |(_, kind, detail): &(String, &str, String)| {
            *kind == "other" && detail.starts_with(start)
        };
        run.every.iter().any(named)
    };
    println!("typed at the point: {:?}", run.past_unit());
    assert!(
        recorded("turn journal: ") && recorded("node "),
        "the comparison records the turn: {:?}",
        run.every
    );

    // Fields that differ in their label, their text and their name for `Find`.
    let plan = two_fields();
    let (straight, upper, fields, _) = first_seen(&plan, false);
    let (exchanged, other, ..) = first_seen(&plan, true);
    assert_eq!((upper, other), (Some(fields[1]), Some(fields[0])));
    let named = |o: &classify::Observation| [o.finds["a"], o.finds["b"]];
    let [a, b] = named(&straight);
    assert_eq!(named(&exchanged), [b, a], "the two are numbered crosswise");
    let d = classify::classify(&straight, &exchanged);
    assert!(d.hits.is_empty(), "today no tap is recorded: {:?}", d.hits);
    let label = format!("node {a} Label: ");
    assert!(
        d.other.as_deref().is_some_and(|o| o.starts_with(&label)),
        "the fields read as their rows exchanged: {:?}",
        d.every
    );
}
