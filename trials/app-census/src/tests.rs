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
    let (mut p,map)=contract::compile_path_all(&root().join("apps/hello/app.contract"),true).unwrap();
    let map=map.unwrap();
    let mut v=json!({"app":"apps/hello","compiler":{"counts":{}},"engine":{"first_scene":{"Ok":"scene"}},"web":{"exit":0},"audit":audit(&p,&map,&root().join("apps/hello"))});
    control(&v).unwrap();
    p.nodes.to_mut()[0].node_type=exact_kernel::NodeType::Image as u8;
    v["audit"]=audit(&p,&map,&root().join("apps/hello"));
    let refused=control(&v).unwrap_err();
    println!("seeded Image in hello refused: {refused}");
    assert_eq!(v["audit"]["web"]["static node projection"]["count"],1);
    assert_eq!(v["audit"]["apple"]["scene.kind:Image"]["count"],1);
}
#[test]
fn seeded_multiple_refusals_are_all_counted() {
    let app=root().join("apps/hello");
    let (mut plan,map)=contract::compile_path_all(&app.join("app.contract"),true).unwrap();
    let mut node=plan.nodes.iter().next().unwrap();
    plan.nodes.to_mut()[0].node_type=exact_kernel::NodeType::Image as u8;
    node.node_type=exact_kernel::NodeType::Canvas as u8;
    plan.nodes.to_mut().push(node);
    let result=audit(&plan,&map.unwrap(),&app);
    assert_eq!(result["web"]["static node projection"]["count"],2);
    assert_eq!(result["apple"]["scene.kind:Image"]["count"],1);
    assert_eq!(result["apple"]["scene.kind:Canvas"]["count"],1);
    println!("seeded Image and Canvas sites retained together across both hosts");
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
    let mut paths=vec![]; discover(&root().join("apps/web-fixture"),&mut paths);
    assert_eq!(paths.len(),9);
    let mut f=Findings::default();
    for site in ["a","b","a"] {f.add("s","c",site,"fixture:1".into(),"table");}
    let v=f.value(); assert_eq!(v["s"]["c"]["count"],2);
    assert_eq!(v["s"]["c"]["sites"].as_array().unwrap().len(),2);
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
