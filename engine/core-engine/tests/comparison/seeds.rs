//! The classifier's seeds.
use super::*;

/// Each seed mutates one host's observation of a real pair before classification; the
/// classifier names the field and classes the run `other`.
#[test]
fn seeded_classifier_refuses_each_difference() {
    let plan = without_styles(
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
    );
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
    let fresh = |core: &mut Host<CoreEngine<'_>>, interim: &mut Host<Interim>| {
        let (mut a, mut b) = (observe(core, true), observe(interim, true));
        a.handlers = probe(|| hosts(&plan, false).ok().map(|h| h.0));
        b.handlers = probe(|| hosts(&plan, false).ok().map(|h| h.1));
        (a, b)
    };
    let (control, reference) = fresh(&mut core, &mut interim);
    let empty = scene::Scene::empty();
    let unmodified = classify::classify(&control, &reference, [&empty, &empty]);
    assert_eq!(unmodified.other, None, "the pair agrees before a seed");
    assert!(control.finds.contains_key("a") && control.finds.contains_key("b"));
    assert_eq!(control.controls.len(), 2, "both fields take input");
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
        (
            "a control centred over its sibling",
            "hit at core control",
            {
                let (a, b) = (node("a"), node("b"));
                Box::new(move |o, _| {
                    let over = o.controls[&b].0;
                    o.controls.insert(a, (over, a));
                })
            },
        ),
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
        let previous = [&seeded.scene, &reference.scene].map(|s| scene::Scene {
            count: s.count,
            geometry: s.geometry.clone(),
            properties: s.properties.clone(),
        });
        let found = classify::classify(&seeded, &reference, [&previous[0], &previous[1]]);
        let other = found
            .other
            .unwrap_or_else(|| panic!("seed {seed} classed {:?}", found.geometry));
        assert!(other.contains(field), "seed {seed}: {other}");
        println!("seed {seed} refused: {other}");
    }
}
