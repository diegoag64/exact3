use super::*;

fn entry(t: &mut Tables, visit: u64, node: u32, order: u32) {
    t.sides.entries.insert(
        visit,
        (
            Entry {
                visit,
                node,
                outlet: 100,
                order,
                ..Default::default()
            },
            format!("/{visit}"),
        ),
    );
}
pub(super) fn comparison_programs() -> Vec<Value> {
    let base = list();
    let mut pending = base.clone();
    entry(&mut pending, 1, 0, 0);
    let mut realised = base.clone();
    entry(&mut realised, 1, 1, 0);
    let mut replaced = realised.clone();
    entry(&mut replaced, 1, 3, 0);
    let mut pair = base.clone();
    entry(&mut pair, 1, 1, 0);
    entry(&mut pair, 2, 3, 1);
    let mut swapped = pair.clone();
    entry(&mut swapped, 1, 3, 0);
    entry(&mut swapped, 2, 1, 1);
    let mut stack = pair.clone();
    entry(&mut stack, 1, 1, 1);
    entry(&mut stack, 2, 3, 0);
    let mut roots = base.clone();
    roots.roots = vec![1, 3];
    roots.items.remove(0);
    let mut reversed = roots.clone();
    reversed.roots.reverse();
    // Changing roots is ordering work even when no Node record changes.
    let mut overlap = app("root-order-only", vec![roots, reversed]);
    overlap["press"] = json!(1);
    let mut stack_fixture = app("outlet-stack-order-only", vec![pair.clone(), stack]);
    stack_fixture["press"] = json!(1);
    let mut pushed = app("pushed-entry-back", vec![pair.clone()]);
    pushed["pop"] = json!(100);
    let mut result = vec![
        app("entry-realised-later", vec![pending, realised.clone()]),
        app("entry-content-replaced", vec![realised, replaced]),
        app("entries-swap-nodes", vec![pair.clone(), swapped]),
        stack_fixture,
        overlap,
        pushed,
    ];
    // Only the environment changes: no scene node, text, font or entry record is published.
    for (name, facts) in [
        (
            "body-font-only",
            json!({"contentSize":"UICTContentSizeCategoryXXL"}),
        ),
        ("colour-scheme-only", json!({"scheme":"dark"})),
        ("layout-direction-only", json!({"direction":"rtl"})),
    ] {
        let mut fixture = app(name, vec![base.clone()]);
        fixture["revisions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"environment":facts}));
        result.push(fixture);
    }
    let mut same = base.clone();
    entry(&mut same, 1, 1, 0);
    entry(&mut same, 2, 3, 1);
    for (_, url) in same.sides.entries.values_mut() {
        *url = "/same#section".into();
    }
    let mut duplicate = app("two-visits-one-url", vec![same]);
    duplicate["pop"] = json!(100);
    result.push(duplicate);
    let mut pending = base.clone();
    entry(&mut pending, 1, 1, 0);
    entry(&mut pending, 2, 0, 1);
    // A pending entry still names the outlet it covers.
    let mut realised = pending.clone();
    realised.sides.entries.get_mut(&2).unwrap().0.node = 3;
    realised.sides.entries.get_mut(&2).unwrap().0.outlet = 100;
    result.push(app("zero-outlet-realised-later", vec![pending, realised]));
    let mut generation = base.clone();
    generation.items[1].node.generation = 2;
    result.push(app("generation-replaced", vec![base.clone(), generation]));
    let mut deleted = base.clone();
    deleted.items.retain(|i| ![3, 4].contains(&i.node.node));
    deleted.items[0].children = vec![1];
    deleted.sides.texts.remove(&4);
    let mut whole = app("whole-drops-nodes", vec![base.clone()]);
    let mut p = Producer::new(1, 1).unwrap();
    let mut r = p.next(deleted).unwrap().unwrap();
    r.header.revision = 2;
    r.header.base = 1;
    whole["revisions"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::to_value(r).unwrap());
    result.push(whole);
    let mut resized = result
        .iter()
        .find(|c| c["name"] == "two-visits-one-url")
        .unwrap()
        .clone();
    resized["name"] = json!("viewport-then-pop");
    resized["revisions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"environment":{"width":280,"height":500}}));
    result.push(resized);
    let mut authored = base.clone();
    authored
        .sides
        .fonts
        .insert(2, (exact_scene::Font { node: 2, size: 17. }, String::new()));
    let mut removed = authored.clone();
    removed.sides.fonts.clear();
    let mut font = app("authored-font-then-removal", vec![authored, removed]);
    font["revisions"].as_array_mut().unwrap().insert(
        1,
        json!({"environment":{"contentSize":"UICTContentSizeCategoryXXL"}}),
    );
    result.push(font);
    let mut ink = base.clone();
    ink.sides.colours.insert(
        2,
        (
            exact_scene::TextColour {
                node: 2,
                light: 0xff0000ff,
                dark: 0x00ff00ff,
            },
            String::new(),
        ),
    );
    let mut changed = ink.clone();
    changed.sides.colours.get_mut(&2).unwrap().0.dark = 0x0000ffff;
    let mut colours = app("ink-pair-scheme-ink-only", vec![ink, changed]);
    colours["revisions"]
        .as_array_mut()
        .unwrap()
        .insert(1, json!({"environment":{"scheme":"dark"}}));
    result.push(colours);
    // PaintOrder selects the projected sibling order even without a changed child list.
    let mut rank = base.clone();
    rank.sides.stacking.insert(
        1,
        (
            exact_scene::PaintOrder {
                node: 1,
                rank: 2,
                ..Default::default()
            },
            String::new(),
        ),
    );
    result.push(app(
        "stacking-disagrees-with-children",
        vec![base.clone(), rank],
    ));
    result.push(super::schema::named(
        "structure",
        "insert",
        "joined-content-name",
    ));
    result.push(super::schema::named(
        "Paint.background_dark",
        "set",
        "authored-rounded-paint",
    ));
    result.push(super::schema::named(
        "Paint.top_light",
        "set",
        "wide-box-top-border-colour",
    ));
    let ops = super::schema::operations();
    let paint = ops.iter().position(|op| op.field == "Paint.node").unwrap();
    let clip = ops
        .iter()
        .position(|op| op.field == "ClipRect.x" && op.action == "set")
        .unwrap();
    let mut own = super::schema::case(&ops, &[paint, clip]);
    own["name"] = json!("authored-scroll-paint");
    result.push(own);
    let mut scrolled = super::schema::base();
    entry(&mut scrolled, 1, 50, 0);
    scrolled.sides.entries.get_mut(&1).unwrap().1 = "/list#section".into();
    let mut pushed = scrolled.clone();
    entry(&mut pushed, 2, 60, 1);
    let mut returned = app(
        "entry-scroll-offset-restored",
        vec![scrolled.clone(), pushed, scrolled],
    );
    returned["personScroll"] = json!(true);
    returned["press"] = json!(1);
    result.push(returned);
    let replies = notes_replies();
    result.extend([
        json!({"name":"ack-held-one-update","timing":1,"replies":replies}),
        json!({"name":"ack-held-two-updates","timing":2,"replies":replies}),
    ]);
    result.extend(super::rulings::programs());
    result.extend(super::buttons::programs());
    result.extend(super::fields::programs());
    result
}

#[test]
#[ignore = "creates and deletes its own simulator for the native platform title"]
fn native_button_has_platform_appearance_and_title() {
    let mut t = list();
    t.items[1].node.kind = Kind::Button as u32;
    let mut fixture = app("native-button", vec![t]);
    fixture["nativeButton"] = json!(1);
    assert_future_piece(fixture);
}
#[test]
#[ignore = "A press outside bounds and inside authored hit slop must reach its control before hit-region projection lands."]
fn authored_hit_slop_reaches_the_control() {
    let mut t = list();
    t.items[1].node.x = 30.;
    t.items[3].node.y = 70.;
    t.sides.slops.insert(
        1,
        (
            exact_scene::Slop {
                node: 1,
                left: 20.,
                ..Default::default()
            },
            String::new(),
        ),
    );
    let mut fixture = app("authored-hit-slop", vec![t]);
    fixture["hitSlop"] = json!(1);
    assert_future_piece(fixture);
}

pub(super) fn install_cases(
    device: &mut Simulator,
    product: &Product,
    cases: &[Value],
) -> Result<()> {
    fs::write(
        product.bundle.join("fixtures-scenes.json"),
        serde_json::to_vec(cases).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &exact_apple_tool::strings(&["--force", "--sign", "-", product.bundle.to_str().unwrap()]),
    )?;
    device.install(product)
}
#[path = "qualification.rs"]
mod qualification;
pub(crate) use qualification::qualify;

fn assert_future_piece(fixture: Value) {
    let run = || -> Result<()> {
        build::prebuild(true)?;
        let product = build::build_app(
            Options {
                reference: false,
                simulator: true,
                development: true,
            },
            "notes",
        )?;
        let mut device = Simulator::create()?;
        install_cases(&mut device, &product, std::slice::from_ref(&fixture))?;
        let (record, pid) = device.launch(
            &product,
            "future-piece.json",
            &["--notes-suite", "--applier-fixtures"],
        )?;
        device.stop(pid)?;
        let errors = &record["fixtures"][0]["failures"];
        check(
            errors == &json!([]),
            &format!("{}: {errors}", fixture["name"]),
        )?;
        Ok(())
    };
    run().unwrap();
}

#[test]
fn awaited_list_names_existing_comparisons() {
    let table: toml::Value = toml::from_str(include_str!("../../../awaited.toml")).unwrap();
    let cases = [
        programs(),
        comparison_programs(),
        super::schema::simulator_cases(),
    ]
    .concat();
    for row in table
        .get("failure")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = row["case"].as_str().unwrap();
        assert!(
            name == super::schema::CLIP_READER_CASE
                || cases.iter().any(|case| case["name"] == name)
                || (name.starts_with("notes/")
                    && super::super::notes::case_names().contains(&name[6..].to_string())),
            "awaited comparison {name} is absent"
        );
    }
}

#[test]
fn temporal_and_order_fixtures_publish_only_the_claimed_changes() {
    let cases = comparison_programs();
    for name in [
        "root-order-only",
        "outlet-stack-order-only",
        "entry-realised-later",
        "entry-content-replaced",
        "entries-swap-nodes",
    ] {
        let case = cases.iter().find(|c| c["name"] == name).unwrap();
        let revisions = case["revisions"].as_array().unwrap();
        let last = revisions.last().unwrap();
        assert_eq!(
            last["nodes"],
            json!([]),
            "{name} must change no node records"
        );
        for field in ["texts", "fonts", "labels", "roles"] {
            assert_eq!(last[field], json!([]), "{name}: unexpected {field}");
        }
    }
}
/// The scripted notes replies, from the table the in-process carrier reads.
fn notes_replies() -> Value {
    let table: toml::Value = toml::from_str(include_str!("../../../fixtures.toml")).unwrap();
    let mut rows = serde_json::to_value(&table["reply"]).unwrap();
    for row in rows.as_array_mut().unwrap() {
        let body = row["body"].as_str().unwrap();
        row["body"] = json!(fs::read_to_string(root().join("apps/notes").join(body)).unwrap());
    }
    rows
}
