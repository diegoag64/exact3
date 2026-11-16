use super::*;
fn control(v:&Value)->Result<(),String> {
    if v["compiler"]["counts"]!=json!({}) { return Err("compiler control refused".into()); }
    if v["engine"]["first_scene"]["Ok"].is_null() { return Err("engine control has no scene".into()); }
    if v["web"]["exit"]!=0 { return Err("web control refused".into()); }
    if v["audit"]["web"].as_object().is_some_and(|c|!c.is_empty()) { return Err("web table control refused".into()); }
    if v["audit"]["engine"].as_object().is_some_and(|c|!c.is_empty()) { return Err("engine table control refused".into()); }
    if let Some(classes)=v["audit"]["apple"].as_object() {
        if classes.len()!=1 || classes["style not carried:text_align"]["count"]!=1 || v["app"]!="apps/notes" { return Err("new Apple control finding".into()); }
    }
    Ok(())
}
#[test]
fn controls_stay_clean() {
    for name in ["hello","notes"] { control(&survey(&root().join(format!("apps/{name}")))).unwrap(); }
}
#[test]
fn seeded_control_node_refuses_through_the_same_audit() {
    let (mut p, map) =
        contract::compile_path_all(&root().join("apps/hello/app.contract"), true).unwrap();
    let map = map.unwrap();
    let mut v = json!({"app":"apps/hello","compiler":{"counts":{}},"engine":{"first_scene":{"Ok":"scene"}},"web":{"exit":0},"audit":audit(&p,&map,&root().join("apps/hello"))});
    control(&v).unwrap();
    p.nodes.to_mut()[0].node_type = exact_kernel::NodeType::NativeView as u8;
    v["audit"] = audit(&p, &map, &root().join("apps/hello"));
    let refused = control(&v).unwrap_err();
    println!("seeded NativeView in hello refused: {refused}");
    assert_eq!(v["audit"]["web"]["static node projection"]["count"], 1);
    assert_eq!(v["audit"]["apple"]["scene.kind:NativeView"]["count"], 1);
}
#[test]
fn seeded_multiple_refusals_are_all_counted() {
    let app = root().join("apps/hello");
    let (mut plan, map) = contract::compile_path_all(&app.join("app.contract"), true).unwrap();
    let mut node = plan.nodes.iter().next().unwrap();
    plan.nodes.to_mut()[0].node_type = exact_kernel::NodeType::NativeView as u8;
    node.node_type = exact_kernel::NodeType::Canvas as u8;
    plan.nodes.to_mut().push(node);
    let result = audit(&plan, &map.unwrap(), &app);
    assert_eq!(result["web"]["static node projection"]["count"], 2);
    assert_eq!(result["apple"]["scene.kind:NativeView"]["count"], 1);
    assert_eq!(result["apple"]["scene.kind:Canvas"]["count"], 1);
    println!("seeded NativeView and Canvas sites retained together across both hosts");
}
#[test]
fn seeded_link_omission_is_refused_by_name() {
    let p=contract::compile_path(&root().join("apps/notes/app.contract")).unwrap();
    let mut links=Interim::required_links(&p.encode()).unwrap();
    links.router=None;
    let e=Interim::from_plan(&p.encode(),1,Box::new(Fixed),DEFAULT_VIEWPORT,links).err().unwrap();
    assert!(e.contains("router"));
    println!("seeded omitted router refused: {e}");
}
#[test]
fn counts_and_whole_fixture_membership_are_not_truncated() {
    let mut paths = vec![];
    discover(&root().join("apps/web-fixture"), &mut paths);
    assert_eq!(paths.len(), 12);
    let mut f = Findings::default();
    for site in ["a", "b", "a"] {
        f.add("s", "c", site, "fixture:1".into(), "table");
    }
    let v = f.value();
    assert_eq!(v["s"]["c"]["count"], 2);
    assert_eq!(v["s"]["c"]["sites"].as_array().unwrap().len(), 2);

}
#[test]
fn ceiling() {
    let lines=include_str!("main.rs").lines().count()+include_str!("tests.rs").lines().count();
    assert!(lines<600,"tool grew to {lines} lines; ceiling is 599");
}
#[test]
fn published_fixture_controls_have_no_web_table_refusals() {
    for name in ["counter","draft","feed","products","routes","saves"] {
        let app=root().join(format!("apps/web-fixture/{name}"));
        let (plan,map)=contract::compile_path_all(&app.join("app.contract"),true).unwrap();
        let a=audit(&plan,&map.unwrap(),&app);
        assert!(a["web"].is_null(),"{name}: {}",a["web"]);
    }
}
#[test]
fn compiler_all_diagnostics_reproduces_the_recorded_refusals() {
    for (name,expected) in [("web-fixture",json!({"lower-unknown-attr":2})),("forma-starter",json!({"forma-dial":2,"lower-attr-value":6}))] {
        let errors=contract::compile_path_all(&root().join(format!("apps/{name}/app.contract")),true).err().unwrap();
        let mut counts=BTreeMap::<String,usize>::new();
        for e in errors {*counts.entry(e.id).or_default()+=1;}
        assert_eq!(json!(counts),expected);
    }
}
/// The web's style refusals for Caltrain and Duo Lab: by the table audit, as the
/// census counts them, and by value, each constant binding printed through the table.
#[test]
fn web_styles_recounted_for_caltrain_and_duo_lab() {
    let (mut table, mut value) = (BTreeMap::<String, (usize, std::collections::BTreeSet<String>)>::new(), BTreeMap::<String, usize>::new());
    for name in ["caltrain", "duo-lab"] {
        let app = root().join(format!("apps/{name}"));
        let (p, map) = contract::compile_path_all(&app.join("app.contract"), true).unwrap();
        let map = map.unwrap();
        for (class, v) in audit(&p, &map, &app)["web"].as_object().unwrap() {
            let Some(style) = class.strip_prefix("style ").and_then(|c| c.strip_suffix(" projection")) else { continue };
            let row = table.entry(style.into()).or_default();
            row.0 += v["count"].as_u64().unwrap() as usize;
            row.1.extend(v["sites"].as_array().unwrap().iter().map(|s| format!("{name} {}", s["location"])));
        }
        for b in p.bindings.iter().filter(|b| b.kind == exact_plan::BindingKind::Style && projection::STYLES.iter().any(|(s, ..)| *s as u16 == b.id)) {
            let constant = match lowering::lower(&p, b.expr).map(|l| l.value) {
                Ok(lowering::Expr::Number(n)) => exact_plan::Value::Number(n),
                Ok(lowering::Expr::Text(t)) => exact_plan::Value::str(&t),
                _ => { *value.entry("state-bound (not this pass)".into()).or_default() += 1; continue }
            };
            let mut style = exact_kernel::StyleProps::default();
            let outcome = exact_runner::bridge::set_binding_style(&mut style, &b, &constant, &p).map_err(|e| format!("{e:?}"))
                .and_then(|id| projection::styles::declaration(&style, id, &p).map(|_| "printed".to_string()));
            *value.entry(outcome.unwrap_or_else(|e| e.split(" (").next().unwrap().to_string())).or_default() += 1;
        }
    }
    let locations: std::collections::BTreeSet<_> = table.values().flat_map(|r| r.1.iter()).collect();
    for (style, (sites, at)) in &table { println!("table refuses {style}: {sites} sites, {} locations", at.len()); }
    println!("table refuses {} styles, {} sites, {} locations; by value: {value:?}", table.len(), table.values().map(|r| r.0).sum::<usize>(), locations.len());
    assert_eq!(table.keys().map(String::as_str).collect::<Vec<_>>(), ["position_area", "tint_color", "transition"]);
}

#[test]
fn web_nodes_and_props_recount() {
    let mut rows = serde_json::Map::new();
    let mut apps = serde_json::Map::new();
    let mut paths = vec![];
    for name in [
        "hello",
        "notes",
        "caltrain",
        "web-fixture",
        "forma-starter",
        "duo-lab",
    ] {
        let app = root().join(format!("apps/{name}"));
        if name == "web-fixture" {
            discover(&app, &mut paths);
        } else {
            paths.push(app);
        }
    }
    assert_eq!(paths.len(), 17);
    for app in paths {
        let name = app
            .strip_prefix(root().join("apps"))
            .unwrap()
            .to_str()
            .unwrap();
        let (plan, map) = match contract::compile_path_all(&app.join("app.contract"), true) {
            Ok(compiled) => compiled,
            Err(errors) => {
                apps.insert(
                    name.into(),
                    json!({"unknown":errors.iter().map(|e|&e.id).collect::<Vec<_>>()}),
                );
                continue;
            }
        };
        let findings = audit(&plan, &map.unwrap(), &app);
        let mut classes = serde_json::Map::new();
        if let Some(web) = findings["web"].as_object() {
            for (class, value) in web {
                if class.contains(" node projection") || class.contains(" property ") {
                    rows.insert(format!("{name}/{class}"), value.clone());
                    classes.insert(class.clone(), value.clone());
                }
            }
        }
        apps.insert(name.into(), json!({"classes":classes}));
    }
    let before: Value = serde_json::from_str(include_str!("../data/nodes-before.json")).unwrap();
    for (class, value) in &rows {
        assert!(
            value["count"].as_u64().unwrap() <= before["classes"][class]["count"].as_u64().unwrap(),
            "new class {class}"
        );
    }
    let data = json!({"classes":rows,"apps":apps});
    if let Some(path) = std::env::var_os("EXACT_NODES_RECOUNT") {
        std::fs::write(path, serde_json::to_vec_pretty(&data).unwrap()).unwrap();
    }
    println!("{data}");
}

/// The web expression classes, by class: sites and distinct source locations. Run before and after a lowering change.
#[test]
#[ignore = "a recount, printed"]
fn web_expression_classes() {
    let mut apps=vec![]; for a in ["hello","notes","caltrain","web-fixture","forma-starter","duo-lab"] { let p=root().join(format!("apps/{a}")); if a=="web-fixture" {discover(&p,&mut apps);} else {apps.push(p);} }
    let mut total=BTreeMap::<String,(usize,std::collections::BTreeSet<String>)>::new();
    for app in apps { let Ok((p,map))=contract::compile_path_all(&app.join("app.contract"),true) else { continue };
        let web=audit(&p,&map.unwrap(),&app)["web"].clone();
        for (class,v) in web.as_object().into_iter().flatten() { for s in v["sites"].as_array().unwrap().iter().filter(|s|s["evidence"].as_str().unwrap().starts_with("existing expr")) {
            let e=total.entry(class.clone()).or_default(); e.0+=1; e.1.insert(s["location"].as_str().unwrap().to_string()); println!("site {} {class} {}",public(&app.display().to_string()),s["location"]);
        }}
    }
    for (class,(n,locations)) in &total { println!("class {n} {} {class}",locations.len()); }
    println!("total {} sites, {} locations",total.values().map(|v|v.0).sum::<usize>(),total.values().flat_map(|v|v.1.iter()).collect::<std::collections::BTreeSet<_>>().len());

}
