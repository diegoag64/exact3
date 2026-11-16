use super::*;
use exact_scene::{ClipRect, Paint, Slop};

pub fn programs() -> Vec<Value> {
    let mut overflow = super::schema::base();
    overflow.items.iter_mut().find(|i| i.node.node == 2).unwrap().node.y = 180.;
    let mut scrolling = app("overflowing-label-can-scroll", vec![overflow]);
    scrolling["personScroll"] = json!(true);
    scrolling["scrollTarget"] = json!(2);
    let mut slop = super::schema::base();
    let parent = &mut slop.items.iter_mut().find(|i| i.node.node == 70).unwrap().node;
    parent.flags = flag::FOCUSABLE; parent.width = 5.;
    slop.sides.slops.insert(1, (Slop { node: 1, left: 20., ..Default::default() }, String::new()));
    let mut slop = app("slop-past-a-view-parent", vec![slop]);
    slop["personScroll"] = json!(true); slop["hitSlop"] = json!(1); slop["press"] = json!(1);
    let mut paint = Tables { roots: vec![1, 3], items: vec![node(1, Kind::Pressable, vec![]), node(3, Kind::Pressable, vec![])], ..Default::default() };
    for i in &mut paint.items { i.node.height = 100.; }
    paint.items[1].node.x = 180.;
    let p = Paint { node: 1, background_light: 0x334455ff, background_dark: 0x334455ff,
        top: 10., right: 20., bottom: 30., left: 40., top_light: 0xff0000ff, top_dark: 0xff0000ff,
        right_light: 0x00ff00ff, right_dark: 0x00ff00ff, bottom_light: 0x0000ffff, bottom_dark: 0x0000ffff,
        left_light: 0xffff00ff, left_dark: 0xffff00ff, top_left_x: 24., top_left_y: 24., top_right_x: 12., top_right_y: 12.,
        bottom_right_x: 20., bottom_right_y: 20., bottom_left_x: 8., bottom_left_y: 8. };
    paint.sides.paints.insert(1, (p, String::new()));
    paint.sides.paints.insert(3, (Paint { node: 3, top_left_x: 0., top_left_y: 0., top_right_x: 0., top_right_y: 0., bottom_right_x: 0., bottom_right_y: 0., bottom_left_x: 0., bottom_left_y: 0., ..p }, String::new()));
    let mut painted = app("web-border-corners-and-joins", vec![paint]);
    // Chrome, at scale one: solid interiors and points on either side of each diagonal join.
    painted["webPixels"] = json!([[1,0,0,[0,0,0,0]],[1,24,1,[255,0,0,255]],[1,80,50,[51,68,85,255]],
        [3,1,1,[255,255,0,255]],[3,20,1,[255,0,0,255]],[3,20,8,[255,255,0,255]],[3,159,1,[0,255,0,255]]]);
    let mut clipped = super::schema::base();
    clipped.sides.clips.insert(50, (ClipRect { node: 50, x: 5., y: 5., width: 140., height: 85. }, String::new()));
    let mut clipped = app("scroll-clip-stays-in-own-box", vec![clipped]);
    clipped["personScroll"] = json!(true); clipped["fixedClip"] = json!(50);
    let mut pages = list(); pages.items[0].node.width = 400.;
    for (visit, id) in [(1, 1), (2, 3)] { pages.sides.entries.insert(visit, (Entry { visit, node: id, outlet: 100, order: visit as u32, ..Default::default() }, format!("/{visit}"))); }
    let mut back = app("back-follows-previous-title", vec![pages]);
    back["pop"] = json!(100); back["previousTitle"] = json!("Previous page");
    let mut loose = list();
    loose.items.iter_mut().find(|i| i.node.node == 3).unwrap().node.y = 200.;
    loose.sides.entries.insert(1, (Entry { visit: 1, node: 1, outlet: 100, ..Default::default() }, "/1".into()));
    let mut loose = app("outlet-loose-child-paints-above-stack", vec![loose]); loose["press"] = json!(3);
    let mut boxed = Tables { roots: vec![1], items: vec![node(1, Kind::Box, vec![])], ..Default::default() };
    boxed.sides.paints.insert(1, (Paint { node: 1, background_light: 0xff0000ff, background_dark: 0xff0000ff, ..Default::default() }, String::new()));
    // Whole, then a Paint-only removal and a Paint-only upsert: each retiers the box on UIKit.
    let mut plain = boxed.clone(); plain.sides.paints.clear();
    let mut boxed = app("paint-row-requires-uikit-view", vec![boxed.clone(), plain, boxed]); boxed["paintRequiresView"] = json!(1);
    let disabled=super::schema::named("Node.flags.disabled","set","disabled-platform-trait");
    let mut reading=list();
    reading.items.iter_mut().find(|i|i.node.node==3).unwrap().node.y=200.;
    reading.sides.entries.insert(1,(Entry {visit:1,node:1,outlet:100,..Default::default()},"/1".into()));
    reading.sides.entries.insert(2,(Entry {visit:2,order:1,..Default::default()},"/2".into()));
    let mut reading=app("back-reads-before-outside",vec![reading]);reading["backBeforeOutside"]=json!(3);
    vec![scrolling, slop, painted, clipped, back, loose, boxed, disabled, reading]
}
#[test]
#[ignore = "creates and deletes its own simulator for the settled platform rules"]
fn applier_rulings() -> Result<()> {
    build::prebuild(true)?;
    let product = build::build_app(Options { reference: false, simulator: true, development: true }, "notes")?;
    let mut device = Simulator::create()?; let mut cases = programs();
    let mut slop=super::schema::named("Slop.top","set","changed-slop-row");slop["personScroll"]=json!(true);cases.push(slop);
    for action in ["push","pop","replace","same-url","pending","realise","inherit","outlet","order"] {
        cases.push(super::schema::named("Entry",action,&format!("changed-entry-{action}")));
    }
    super::products::install_cases(&mut device, &product, &cases)?;
    let (record, pid) = device.launch(&product, "rulings.json", &["--notes-suite", "--applier-fixtures"])?;
    device.stop(pid)?;
    let rows = record["fixtures"].as_array().ok_or("rulings returned no cases")?;
    let failures = super::products::qualify(&cases, rows);
    for row in rows { eprintln!("{}: {}", row["name"], row["failures"]); }
    assert!(failures.is_empty(), "{}", failures.join("\n")); Ok(())
}
