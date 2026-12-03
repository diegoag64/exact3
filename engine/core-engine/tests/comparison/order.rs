//! The order of a mount's children (LLP 1190 C10, "Which sibling is which").
//!
//! Siblings stand in the document's order. Of two that overlap, the one of greater
//! stacking rank is above, and of two of equal rank the later one; a tap takes the
//! topmost. Each way an engine orders the children of a mount is read here on each engine
//! alone: every parent's whole child list, a panel that holds nothing and a windowed
//! list's gaps among them, against the list the plan's source gives. Then on the two
//! beside each other, where every node is one place in both scenes and every place one
//! node.
use super::*;

/// What an exchange of two siblings in one engine is to the comparison.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fails {
    /// A node the comparison had named before the step stands elsewhere in its parent's
    /// list: the two scenes' lists differ, and every name is still one place.
    Order,
    /// Two nodes the step mounts take each other's names: each name is two places, and
    /// the lists read alike.
    Places,
}

/// What the document shows after a step.
enum Document {
    /// Every parent's child list, as `shown` writes the scene.
    Whole(String),
    /// A windowed list's rows in the list's order, and what `shown` writes before and
    /// after the list's children. The scene holds a run of at least four of the rows,
    /// each in its holder and in the list's order, a gap before the run where rows
    /// precede it and a gap after it where rows follow.
    Window(Vec<String>, [String; 2]),
}

struct Step {
    /// What makes the step: a button's name, `scroll` and an offset of the list, or
    /// nothing for the first publication.
    input: String,
    document: Document,
    /// Two siblings as `shown` writes them, adjacent in one parent's list after the
    /// step, and what their exchange in one engine is. None where the step's revision
    /// lists no parent of two children, so that no two siblings can be exchanged in it.
    exchange: Option<(String, String, Fails)>,
}

/// One way siblings come to stand under a parent: a plan, and the steps that mount,
/// insert, move and remount them.
struct Way {
    name: &'static str,
    source: String,
    steps: Vec<Step>,
}

fn quoted(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| format!("{text:?}")).collect()
}

fn ways() -> Vec<Way> {
    let button = |name: &str| {
        format!("      button press={name} testId=\"{name}\"\n        text \"press {name}\"\n")
    };
    let pressed = |names: &[&str]| -> Vec<String> {
        (names.iter().map(|n| format!("[\"press {n}\"]"))).collect()
    };
    let list = |children: &[String]| format!("[{}]", children.join(" "));
    let pair = |(a, b, fails): (&str, &str, Fails)| Some((a.to_owned(), b.to_owned(), fails));
    let step = |input: &str, document: String, exchange: Option<(String, String, Fails)>| Step {
        input: input.to_owned(),
        document: Document::Whole(document),
        exchange,
    };
    use Fails::{Order, Places};
    // Static siblings with a conditional between them: an arm inserted before an
    // existing sibling, replaced by the other, and mounted again in the slots it left.
    let beside = format!(
        "component App\n  state on = true\n  action flip\n    on = !on\n  view\n    column\n      text \"a\"\n      if on\n        text \"b\"\n        text \"c\"\n      else\n        text \"x\"\n      text \"d\"\n{}",
        button("flip")
    );
    let column = |texts: &[&str], buttons: &[&str]| {
        let mut children = quoted(texts);
        children.extend(pressed(buttons));
        list(&children)
    };
    let (on, off) = (
        column(&["a", "b", "c", "d"], &["flip"]),
        column(&["a", "x", "d"], &["flip"]),
    );
    // Keyed rows between static siblings: a row inserted before the first, the rows
    // moved, rows removed, and rows made in the slots those left, between kept ones. A
    // row's first node is written under the row's identity in its list.
    let lists = [
        ("", vec!["b", "c", "d"], ("s:b\"b\"", "s:c\"c\"", Places)),
        (
            "front",
            vec!["a", "b", "c", "d"],
            ("s:a\"a\"", "s:b\"b\"", Order),
        ),
        (
            "turn",
            vec!["d", "a", "c", "b"],
            ("s:d\"d\"", "s:a\"a\"", Order),
        ),
        ("fewer", vec!["c", "d"], ("s:c\"c\"", "s:d\"d\"", Order)),
        (
            "more",
            vec!["e", "c", "f", "d", "g"],
            ("s:f\"f\"", "s:d\"d\"", Order),
        ),
    ];
    let literal = |rows: &[&str]| format!("[{}]", quoted(rows).join(", "));
    let mut keyed = format!("component App\n  state rows = {}\n", literal(&lists[0].1));
    for (name, rows, _) in &lists[1..] {
        writeln!(keyed, "  action {name}\n    rows = {}", literal(rows)).unwrap();
    }
    keyed.push_str(
        "  view\n    column\n      text \"head\"\n      for item in rows key=item\n        text item\n      text \"tail\"\n",
    );
    let presses: Vec<&str> = lists[1..].iter().map(|(name, ..)| *name).collect();
    for name in &presses {
        keyed.push_str(&button(name));
    }
    let between = |rows: &[&str]| {
        let mut children = quoted(&["head"]);
        children.extend(rows.iter().map(|row| format!("s:{row}{row:?}")));
        children.extend(quoted(&["tail"]));
        children.extend(pressed(&presses));
        list(&children)
    };
    // Rows that repeat one key: the plan tells them apart by which repeat each is, and
    // a third repeat is mounted after the two that stand.
    let repeated = format!(
        "component App\n  state rows = [\"k\", \"k\"]\n  action more\n    rows = [\"k\", \"k\", \"k\"]\n  view\n    column\n      for item in rows key=item\n        text item\n{}",
        button("more")
    );
    let repeats = |rows: &[&str]| {
        let mut children: Vec<String> = rows.iter().map(|row| format!("{row}\"k\"")).collect();
        children.extend(pressed(&["more"]));
        list(&children)
    };
    // Two conditionals and keyed rows under one parent, a static sibling between each:
    // an arm and rows mounted between regions that stand, and beside ones that change.
    let several = format!(
        "component App\n  state on = true\n  state rows = [\"m\", \"n\"]\n  action flip\n    on = !on\n  action grow\n    rows = [\"k\", \"m\", \"l\", \"n\"]\n  view\n    column\n      text \"p\"\n      if on\n        text \"q\"\n      text \"r\"\n      for item in rows key=item\n        text item\n      text \"s\"\n      if on\n        text \"t\"\n      else\n        text \"u\"\n{}{}",
        button("flip"),
        button("grow")
    );
    let mixed = |before: &[&str], rows: &[&str], after: &[&str]| {
        let mut children = quoted(before);
        children.extend(rows.iter().map(|row| format!("s:{row}{row:?}")));
        children.extend(quoted(after));
        children.extend(pressed(&["flip", "grow"]));
        list(&children)
    };
    // A windowed list of sixty rows, of which the scene holds a window: its rows in the
    // list's order and its gaps, at the first publication, with the list turned about,
    // and scrolled, where rows precede the window too.
    let numbers = |turned: bool| -> Vec<u32> {
        let rows = 1..=60;
        if turned {
            rows.rev().collect()
        } else {
            rows.collect()
        }
    };
    let numbered = |turned: bool| {
        let rows: Vec<String> = numbers(turned).iter().map(u32::to_string).collect();
        format!("[{}]", rows.join(", "))
    };
    let windowed = format!(
        "component App\n  state turned = false\n  action about\n    turned = true\n  derive rows = turned ? {} : {}\n  view\n    column\n      list virtualized=true estimated-item-height=24 height=96 width=320 overflow-y=\"auto\" testId=\"list\"\n        for i in rows key=i\n          text `row ${{i}}` height=24\n{}",
        numbered(true),
        numbered(false),
        button("about")
    );
    let window = |input: &str, turned: bool, exchange: Option<(String, String, Fails)>| Step {
        input: input.to_owned(),
        document: Document::Window(
            (numbers(turned).iter())
                .map(|i| format!("n:{i}\"row {i}\""))
                .collect(),
            ["[[".to_owned(), "] [\"press about\"]]".to_owned()],
        ),
        exchange,
    };
    // A tab's panels and the entries of a panel's stack, which overlap exactly. The
    // first publication mounts each tab's panel in the router's order, and one entry: that
    // of the panel that holds the route. The other panels hold nothing until the first
    // selection gives each its entry, whichever tab is selected; and an entry pushed
    // stands in the selected tab's panel, after the entry it covers.
    let mut tabs = String::from("routes nav\n  tab t0 \"/\"\n    d0 \"/d0\"\n  tab t1 \"/t1\"\n  tab t2 \"/t2\"\n  notfound\ncomponent App\n  action pick(name: string)\n    nav = select(nav, name)\n  action detail(path: string)\n    nav = push(nav, path)\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\" position=\"relative\" width=320 height=480\n      row role=\"tablist\"\n");
    for t in 0..3 {
        writeln!(tabs, "        button role=\"tab\" aria-controls=\"panel-t{t}\" press=pick(\"t{t}\") testId=\"t{t}\"\n          text \"tab {t}\"").unwrap();
    }
    tabs.push_str(
        "        button press=detail(\"/d0\") testId=\"detail\"\n          text \"open\"\n",
    );
    tabs.push_str("      for tab in nav.tabs key=tab.name\n        column position=\"absolute\" inset=0 role=\"tabpanel\" id=`panel-${tab.name}`\n          for entry in tab.stack key=entry.id\n            column navigationKey=`${entry.id}` position=\"absolute\" inset=0\n              text `panel ${entry.name}`\n");
    let bar = "[[\"tab 0\"] [\"tab 1\"] [\"tab 2\"] [\"open\"]]";
    let entry = |id: u32, name: &str| format!("n:{id}[\"panel {name}\"]");
    let panels = |held: [&[String]; 3]| {
        let mut children = vec![bar.to_owned()];
        for (t, entries) in held.iter().enumerate() {
            children.push(format!("s:t{t}{}", list(entries)));
        }
        list(&children)
    };
    let (e0, e1, e2, e3) = (
        entry(0, "t0"),
        entry(1, "t1"),
        entry(2, "t2"),
        entry(3, "d0"),
    );
    let opened = panels([&[e0.clone()], &[], &[]]);
    let selected = panels([&[e0.clone()], &[e1.clone()], &[e2.clone()]]);
    let pushed = panels([&[e0], &[e1], &[e2.clone(), e3.clone()]]);
    // Selecting a tab gives two panels one entry each: its revision lists no parent of
    // two children.
    vec![
        Way {
            name: "a conditional beside static children",
            source: beside,
            steps: vec![
                step("", on.clone(), pair(("\"b\"", "\"c\"", Places))),
                step("flip", off.clone(), pair(("\"x\"", "\"d\"", Order))),
                step("flip", on, pair(("\"b\"", "\"c\"", Places))),
                step("flip", off, pair(("\"a\"", "\"x\"", Order))),
            ],
        },
        Way {
            name: "keyed rows",
            source: keyed,
            steps: (lists.iter())
                .map(|(name, rows, exchange)| step(name, between(rows), pair(*exchange)))
                .collect(),
        },
        Way {
            name: "rows that repeat a key",
            source: repeated,
            steps: vec![
                step(
                    "",
                    repeats(&["s:k", "d1:s:k"]),
                    pair(("s:k\"k\"", "d1:s:k\"k\"", Places)),
                ),
                step(
                    "more",
                    repeats(&["s:k", "d1:s:k", "d2:s:k"]),
                    pair(("d1:s:k\"k\"", "d2:s:k\"k\"", Order)),
                ),
            ],
        },
        Way {
            name: "several regions under one parent",
            source: several,
            steps: vec![
                step(
                    "",
                    mixed(&["p", "q", "r"], &["m", "n"], &["s", "t"]),
                    pair(("s:m\"m\"", "s:n\"n\"", Places)),
                ),
                step(
                    "flip",
                    mixed(&["p", "r"], &["m", "n"], &["s", "u"]),
                    pair(("\"s\"", "\"u\"", Order)),
                ),
                step(
                    "grow",
                    mixed(&["p", "r"], &["k", "m", "l", "n"], &["s", "u"]),
                    pair(("s:k\"k\"", "s:m\"m\"", Order)),
                ),
                step(
                    "flip",
                    mixed(&["p", "q", "r"], &["k", "m", "l", "n"], &["s", "t"]),
                    pair(("\"q\"", "\"r\"", Order)),
                ),
            ],
        },
        Way {
            name: "a windowed list",
            source: windowed,
            steps: vec![
                window(
                    "",
                    false,
                    pair(("~[n:15\"row 15\"]", "~[n:16\"row 16\"]", Places)),
                ),
                window("about", true, pair(("~[n:45\"row 45\"]", "~[]", Order))),
                window(
                    "scroll 480",
                    true,
                    pair(("~[]", "~[n:44\"row 44\"]", Order)),
                ),
            ],
        },
        Way {
            name: "a tab's panels",
            source: tabs,
            steps: vec![
                step("", opened, pair(("s:t1[]", "s:t2[]", Places))),
                step("t2", selected, None),
                step("detail", pushed, pair((&e2, &e3, Order))),
            ],
        },
    ]
}

/// A scene's nodes as one engine alone shows them, from `id` down, by the scene it
/// published and the places it states: a text as its text, any other node as its
/// children's list in brackets, a row's first nodes under the row's identity in its list,
/// and a node the engine places nowhere under `~`.
fn shown(scene: &Snapshot, identities: &scene::Identities, id: u32) -> String {
    let item = scene.item(id).expect("a live node");
    let above = scene.parent(id).and_then(|parent| identities.place(parent));
    let depth = above.map_or(0, |place| place.keys.len());
    let mut out = match identities.place(id) {
        None => "~".to_owned(),
        Some(place) => place.keys.get(depth..).unwrap_or_default().join("/"),
    };
    let text = scene.row::<exact_scene::Text>(id);
    if let Some((_, text)) = text {
        write!(out, "{text:?}").unwrap();
    }
    if text.is_none() || !item.children.is_empty() {
        let children = item.children.iter();
        let children: Vec<String> = children.map(|c| shown(scene, identities, *c)).collect();
        write!(out, "[{}]", children.join(" ")).unwrap();
    }
    out
}

/// Where a scene departs from the document after a step: what it shows and what the
/// document gives.
fn departs(host: &Host<impl Engine>, way: &Way, at: usize) -> Option<String> {
    let roots = host.scene.tables().roots;
    let roots: Vec<String> = (roots.iter())
        .map(|root| shown(&host.scene, &host.identities, *root))
        .collect();
    let scene = roots.join(" ");
    let document = match &way.steps[at].document {
        Document::Whole(document) => document.clone(),
        Document::Window(rows, [before, after]) => {
            let held = |row: &&String| scene.contains(&format!("~[{row}]"));
            let first = rows.iter().position(|row| held(&row)).unwrap_or(0);
            let count = rows.iter().filter(held).count().max(4);
            let run = rows.iter().skip(first).take(count);
            let mut children: Vec<String> = run.map(|row| format!("~[{row}]")).collect();
            if first > 0 {
                children.insert(0, "~[]".to_owned());
            }
            if first + count < rows.len() {
                children.push("~[]".to_owned());
            }
            format!("{before}{}{after}", children.join(" "))
        }
    };
    let (name, input) = (way.name, &way.steps[at].input);
    (scene != document).then(|| {
        format!("{name}, step {at} {input:?}: the scene shows {scene}, the document {document}")
    })
}

/// The next revision applied and acknowledged. Where `exchange`, the revision is first
/// changed as an engine that mounted the step's two siblings in the other order would
/// give it: their entries in their parent's child list change places. How many of the
/// two the host held before the step; none where nothing was exchanged, which a step
/// that names no siblings must show: its revision lists no parent of two children.
fn receive<E: Engine + Deadlines>(
    host: &mut Host<E>,
    way: &Way,
    step: usize,
    exchange: bool,
) -> Result<Option<usize>, String> {
    let name = format!("{}, step {step}", way.name);
    let mut revision = host.take()?.ok_or(format!("{name}: no revision"))?;
    let mut named = None;
    if let (true, None) = (exchange, &way.steps[step].exchange) {
        let siblings = revision.nodes.iter().find(|n| n.children_count >= 2);
        if let Some(parent) = siblings {
            return Err(format!("{name}: node {} lists siblings", parent.node));
        }
    }
    if let (true, Some((first, second, _))) = (exchange, &way.steps[step].exchange) {
        // The two are found as the engine shows them once the revision stands.
        let (mut scene, mut identities) = (host.scene.clone(), host.identities.clone());
        scene.apply(&revision)?;
        let held = at(&revision.header);
        identities.state(held, host.answers.get(&held).cloned().unwrap_or_default());
        let pair = scene.tables().items.into_iter().find_map(|item| {
            let children = item.children.iter();
            let children: Vec<String> = children.map(|c| shown(&scene, &identities, *c)).collect();
            let at = (children.windows(2)).position(|two| two[0] == *first && two[1] == *second)?;
            Some((item.node.node, [item.children[at], item.children[at + 1]]))
        });
        let (parent, pair) = pair.ok_or(format!("{name}: no siblings {first} {second}"))?;
        let listed = (revision.nodes.iter()).find(|n| n.node == parent);
        let listed = listed.ok_or(format!("{name}: the revision does not list their parent"))?;
        let from = listed.children_offset as usize;
        let entry = |id: u32| {
            let children = &revision.children[from..from + listed.children_count as usize];
            from + children.iter().position(|c| *c == id).expect("a child")
        };
        let entries = pair.map(entry);
        revision.children.swap(entries[0], entries[1]);
        // A node the revision does not state is one the host holds as it was.
        let before = |id: &u32| match revision.nodes.iter().find(|n| n.node == *id) {
            Some(stated) => host.laws.holds(*id, stated.generation),
            None => true,
        };
        named = Some(pair.iter().filter(|id| before(id)).count());
    }
    host.apply(&revision)?;
    let h = revision.header;
    host.received.push(h.revision);
    let shown = Acknowledgement::new(h.session, h.revision, h.generation);
    match host.engine.acknowledge(shown) {
        Verdict::Accepted => Ok(named),
        other => Err(format!("{name}: acknowledgement {other:?}")),
    }
}

/// One step of a way on one host: its input, and the revision that follows.
fn step<E: Engine + Deadlines>(
    host: &mut Host<E>,
    way: &Way,
    at: usize,
    exchange: bool,
) -> Result<Option<usize>, String> {
    let input = &way.steps[at].input;
    let sent = if at == 0 {
        host.engine.open("/").map_err(|e| e.detail)?;
        (Verdict::Queued, Verdict::Accepted)
    } else if let Some(offset) = input.strip_prefix("scroll ") {
        let node = generated::find(host, "list").ok_or("no list")?;
        let motion = ScrollMotion::Offset(offset.parse().unwrap());
        host.send(Event::Scroll {
            node,
            motion,
            position: None,
        })
    } else {
        let node = generated::find(host, input).ok_or(format!("no button {input}"))?;
        host.send(Event::Press { node })
    };
    if sent != (Verdict::Queued, Verdict::Accepted) {
        return Err(format!("{}, step {at} {input:?}: {sent:?}", way.name));
    }
    receive(host, way, at, exchange)
}

/// One way on one engine alone, with the revision of step `exchange` changed: the step
/// at which the scene departs from the document.
fn alone<E: Engine + Deadlines>(
    mut host: Host<E>,
    way: &Way,
    exchange: Option<usize>,
) -> Result<(), (usize, String)> {
    for at in 0..way.steps.len() {
        step(&mut host, way, at, exchange == Some(at)).map_err(|refused| (at, refused))?;
        if let Some(departs) = departs(&host, way, at) {
            return Err((at, departs));
        }
    }
    Ok(())
}

/// Each engine's scene, alone, lists every parent's children in the document's order in
/// every way an engine orders them, at the first publication and at each later step:
/// the rows in their list's order under their identities, a panel that holds nothing
/// where its tab stands, and a windowed list's gaps before and after its rows. The check
/// is seen to fail at every step whose revision lists two siblings: the same engine with
/// that step's revision changed, as if it had listed the step's two siblings in the other
/// order, departs from the document at that step and at no earlier one. A step that
/// names no siblings is shown to list no parent of two children.
#[test]
fn each_engine_lists_every_parents_children_in_the_documents_order() {
    for way in ways() {
        let plan = contract::compile(&way.source).unwrap_or_else(|e| panic!("{}: {e:?}", way.name));
        let core = || hosts(&plan, false).unwrap().0;
        let reference = || hosts(&plan, false).unwrap().1;
        assert_eq!(alone(core(), &way, None), Ok(()), "the core");
        assert_eq!(alone(reference(), &way, None), Ok(()), "the current engine");
        let mut refused = 0;
        for at in 0..way.steps.len() {
            let seeded = [
                alone(core(), &way, Some(at)).err(),
                alone(reference(), &way, Some(at)).err(),
            ];
            if way.steps[at].exchange.is_none() {
                assert_eq!(seeded, [None, None], "{}, step {at}", way.name);
                continue;
            }
            refused += 1;
            for (engine, departs) in ["the core", "the current engine"].iter().zip(seeded) {
                let (step, detail) = departs.unwrap_or_else(|| {
                    panic!("{}, step {at}: {engine} exchanged stands", way.name)
                });
                assert!(
                    step == at && detail.contains("the scene shows"),
                    "{engine}: {detail}"
                );
            }
        }
        println!(
            "{}: {} steps in the document's order on each engine; an exchange of two siblings refused on each at {refused}, and at the others no revision lists two siblings",
            way.name,
            way.steps.len()
        );
    }
}

/// The two engines beside each other in every way: at each step no difference stands
/// past the unit, every node is one place in both scenes and every place one node. A
/// windowed list's row holders and gaps come from no site and are placed by neither
/// engine; every other node is placed by both, and only the rows that repeat a key are
/// told apart by which repeat they are.
#[test]
fn both_engines_place_every_sibling_alike() {
    for way in ways() {
        let plan = contract::compile(&way.source).unwrap();
        let (mut core, mut reference) = hosts(&plan, false).unwrap();
        let mut placed = [0; 4];
        for at in 0..way.steps.len() {
            let stepped = (
                step(&mut core, &way, at, false),
                step(&mut reference, &way, at, false),
            );
            assert_eq!(stepped, (Ok(None), Ok(None)), "{}, step {at}", way.name);
            let seen = (observe(&mut core, true), observe(&mut reference, true));
            let d = classify::classify(&seen.0, &seen.1);
            assert_eq!(d.other, None, "{}, step {at}", way.name);
            for (total, read) in placed.iter_mut().zip(d.placed) {
                *total += read;
            }
        }
        let [alike, holders, gaps, repeated] = placed;
        let windowed = way.name == "a windowed list";
        assert!(
            alike > 0
                && (holders > 0) == windowed
                && (gaps > 0) == windowed
                && (repeated > 0) == (way.name == "rows that repeat a key"),
            "{}: {placed:?}",
            way.name
        );
        println!(
            "{}: {alike} nodes at one place in both scenes, {repeated} of them in a row that repeats a key; placed by neither, {holders} row holders and {gaps} gaps",
            way.name
        );
    }
}

/// An exchange in one engine is a difference of the turn that makes it, in every way and
/// at every step, and it is the difference that belongs. The comparison observes every
/// publication before the step, which agree in order and correspondence, so the nodes
/// mounted earlier keep the names they were given. Nothing is claimed of their
/// coordinates: one of keyed rows holds a height its texts sum to, past the unit, which
/// is the reading's class. Then the core's revision of the step lists the step's two
/// siblings in the other order. Where the comparison had named one of the two, its
/// parent's child list differs and every name is still one place. Where the step mounts
/// both, they take each other's names: the lists read alike and each name is two places.
#[test]
fn an_exchange_in_one_engine_is_the_difference_that_belongs_to_the_step() {
    for way in ways() {
        let plan = contract::compile(&way.source).unwrap();
        let mut failed = [0; 2];
        for exchange in 0..way.steps.len() {
            let (mut core, mut reference) = hosts(&plan, false).unwrap();
            let mut compare = |at: usize| {
                let named = step(&mut core, &way, at, at == exchange).unwrap();
                step(&mut reference, &way, at, false).unwrap();
                let seen = (observe(&mut core, true), observe(&mut reference, true));
                (named, classify::classify(&seen.0, &seen.1))
            };
            for at in 0..exchange {
                // Order and correspondence, which is all `other` holds of a sound turn:
                // a coordinate may stand within the unit, or past it as its texts sum.
                let before = compare(at).1.other;
                assert_eq!(before, None, "{}, step {at} of {exchange}", way.name);
            }
            let (named, d) = compare(exchange);
            let Some((_, _, fails)) = way.steps[exchange].exchange else {
                assert_eq!(
                    (named, d.other),
                    (None, None),
                    "{}, step {exchange}",
                    way.name
                );
                continue;
            };
            let named = named.expect("the step's siblings exchanged");
            let others = (d.every.iter()).filter(|(kind, _)| *kind == "other");
            let others: Vec<&str> = others.map(|(_, detail)| detail.as_str()).collect();
            let places = others.iter().filter(|d| d.starts_with("place of node"));
            let lists = others.iter().filter(|d| d.contains(" children: "));
            let found = (places.count(), lists.count());
            let belongs = match fails {
                Fails::Order => named > 0 && found.0 == 0 && found.1 > 0,
                Fails::Places => named == 0 && found.0 >= 2 && found.1 == 0,
            };
            assert!(
                belongs,
                "{}, step {exchange}: {fails:?} with {named} named before: {others:?}",
                way.name
            );
            failed[usize::from(fails == Fails::Places)] += 1;
        }
        println!(
            "{}: an exchange in the core differs at {} of {} steps: by a changed child list at {}, by crossed places at {}",
            way.name,
            failed[0] + failed[1],
            way.steps.len(),
            failed[0],
            failed[1]
        );
    }
}

/// Which of a plan's two controls, `first` and `second`, its engine's first scene selects
/// at a point of the frame they share.
fn topmost<E: Engine + Deadlines>(host: &mut Host<E>) -> Option<&'static str> {
    host.engine.open("/").unwrap();
    assert_eq!(host.receive(), Ok(Some(Verdict::Accepted)));
    let controls = ["first", "second"].map(|name| generated::find(host, name).expect("a control"));
    let frames = controls.map(|node| {
        let n = host.scene.item(node).unwrap().node;
        (n.x, n.y, n.width, n.height)
    });
    assert_eq!(frames[0], frames[1], "the two stand on one frame");
    let hit = host.scene.hit(48., 20., &|_| (0., 0.));
    let selected = controls.iter().position(|node| Some(*node) == hit)?;
    Some(["first", "second"][selected])
}

/// Which of two overlapping siblings is above (CSS 2.2 appendix E, as a scene's hit reads
/// it): the one of greater stacking rank, whichever is later, and of two of equal rank the
/// later. One overlap of each kind is read on both engines: two positioned controls on
/// one frame, where the later takes the tap; and a positioned control before one in flow
/// on the same frame, where the positioned one takes it though it is the earlier.
#[test]
fn both_engines_put_the_greater_rank_above_and_the_later_of_equal_ranks() {
    let control = |name: &str, positioned: bool| {
        let position = if positioned {
            " position=\"absolute\" top=0 left=0"
        } else {
            ""
        };
        format!("      button{position} width=96 height=40 press=pick(\"{name}\") testId=\"{name}\"\n        text \"pick\"\n")
    };
    for (kind, second_positioned, above) in [
        ("equal ranks", true, "second"),
        ("a positioned control before one in flow", false, "first"),
    ] {
        let source = format!(
            "component App\n  state picked = \"\"\n  action pick(name: string)\n    picked = name\n  view\n    column position=\"relative\" width=320 height=200\n{}{}",
            control("first", true),
            control("second", second_positioned)
        );
        let plan = contract::compile(&source).unwrap_or_else(|e| panic!("{kind}: {e:?}"));
        let (mut core, mut reference) = hosts(&plan, false).unwrap();
        assert_eq!(topmost(&mut core), Some(above), "{kind}: the core");
        assert_eq!(
            topmost(&mut reference),
            Some(above),
            "{kind}: the current engine"
        );
        let seen = (observe(&mut core, true), observe(&mut reference, true));
        let d = classify::classify(&seen.0, &seen.1);
        assert_eq!(d.other, None, "{kind}");
        println!("{kind}: both engines select the {above} control at the point both cover");
    }
}
