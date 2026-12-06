//! End-to-end compiler & Plan IR verification for `LLP 1212.000` adaptive `split` routes,
//! `window=` targeting policies, `empty=` placeholders, and `openWindow(...)` commands.

#[test]
fn adaptive_split_and_window_policies_compile_and_round_trip_plan_wire() {
    let src = r#"
routes nav
  folders "/" split FoldersList width=240 minWidth=600 empty=NoFolder
    folder "/folders/:fid: uint" split NotesList width=300 minWidth=960 empty=NoNote
      note "/folders/:fid: uint/notes/:id: uint" NoteDetail window=reuse
    compose "/compose" modal Compose window=new
  settings "/settings" Settings window=single
  notfound NotFound

component App
  action openDetail(fid: number, id: number)
    nav = open(nav, path("note", fid, id))
  action popOut(fid: number, id: number)
    openWindow(path("note", fid, id))
  action popOutFresh(fid: number, id: number)
    openWindow(path("note", fid, id), reuse=false)
  view
    main navigationKey=`${top(nav).id}`
      outlet

component FoldersList
  view
    text "Folders"

component NotesList
  props
    fid: number
  view
    text `Folder ${fid}`

component NoteDetail
  props
    fid: number
    id: number
  view
    text `Note ${fid}/${id}`

component Compose
  view
    text "Compose"

component Settings
  view
    text "Settings"

component NoFolder
  view
    text "Select a folder"

component NoNote
  view
    text "Select a note"

component NotFound
  props
    url: string
  view
    text url
"#;
    let plan = contract::compile(src).expect("3-pane split + openWindow compiles cleanly");
    let bytes = plan.encode();
    let decoded = exact_plan::Plan::decode(&bytes).expect("plan wire round-trip succeeds");

    assert_eq!(decoded.route_splits.len(), 2);
    assert_eq!(
        decoded.str(decoded.routes[decoded.route_splits[0].route.0 as usize].name),
        "folders"
    );
    assert_eq!(
        (
            decoded.route_splits[0].width,
            decoded.route_splits[0].min_width
        ),
        (240, 600)
    );
    assert_eq!(
        decoded.str(decoded.routes[decoded.route_splits[1].route.0 as usize].name),
        "folder"
    );
    assert_eq!(
        (
            decoded.route_splits[1].width,
            decoded.route_splits[1].min_width
        ),
        (300, 960)
    );

    assert_eq!(decoded.route_windows.len(), 3);
    let win_policy = |name: &str| {
        decoded
            .route_windows
            .iter()
            .find(|w| decoded.str(decoded.routes[w.route.0 as usize].name) == name)
            .map(|w| w.policy)
    };
    assert_eq!(win_policy("note"), Some(1)); // reuse
    assert_eq!(win_policy("settings"), Some(2)); // single
    assert_eq!(win_policy("compose"), Some(3)); // new
    assert_eq!(win_policy("folders"), None); // current omitted (P9)
}

#[test]
fn non_split_single_window_plan_emits_zero_split_and_window_rows() {
    let src = r#"
routes nav
  home "/" Home
    item "/items/:id" Item
  notfound NotFound

component App
  view
    main navigationKey=`${top(nav).id}`
      outlet

component Home
  view
    text "Home"

component Item
  props
    id: string
  view
    text id

component NotFound
  props
    url: string
  view
    text url
"#;
    let plan = contract::compile(src).expect("plain routed app compiles");
    assert!(plan.route_splits.is_empty());
    assert!(plan.route_windows.is_empty());
}

#[test]
fn compile_time_refusals_catch_invalid_splits_empty_components_window_policies_and_open_window() {
    let cases: &[(&str, &str)] = &[
        (
            "route-split-leaf",
            r#"
routes nav
  home "/" split Home
component App
  view
    outlet
component Home
  view
    text "Home"
"#,
        ),
        (
            "route-split-modal",
            r#"
routes nav
  home "/" Home
    sheet "/s" split modal Sheet
      child "/s/c" Child
component App
  view
    outlet
component Home
  view
    text "Home"
component Sheet
  view
    text "Sheet"
component Child
  view
    text "Child"
"#,
        ),
        (
            "route-split-depth",
            r#"
routes nav
  a "/" split A
    b "/b" split B
      c "/b/c" split C
        d "/b/c/d" D
component App
  view
    outlet
component A
  view
    text "A"
component B
  view
    text "B"
component C
  view
    text "C"
component D
  view
    text "D"
"#,
        ),
        (
            "route-split-field",
            r#"
routes nav
  home "/" Home width=320
component App
  view
    outlet
component Home
  view
    text "Home"
"#,
        ),
        (
            "route-split-width",
            r#"
routes nav
  home "/" split Home width=600 minWidth=500
    child "/c" Child
component App
  view
    outlet
component Home
  view
    text "Home"
component Child
  view
    text "Child"
"#,
        ),
        (
            "route-split-empty",
            r#"
shape S
  x: string
source s() as shape S
  url "https://example.com/s"
routes nav
  home "/" split Home empty=ImpureEmpty
    child "/c" Child
component App
  view
    outlet
component Home
  view
    text "Home"
component Child
  view
    text "Child"
component ImpureEmpty
  resource r = s() as shape S else empty()
  view
    text r.x
"#,
        ),
        (
            "route-window-policy",
            r#"
routes nav
  home "/" Home window=invalid
component App
  view
    outlet
component Home
  view
    text "Home"
"#,
        ),
        (
            "route-template",
            r#"
routes nav
  home "/" Home
    note "/notes/:id" Note
component App
  action bad(id: string)
    openWindow(`/notes/${id}`)
  view
    outlet
component Home
  view
    text "Home"
component Note
  props
    id: string
  view
    text id
"#,
        ),
        (
            "type-open-window",
            r#"
routes nav
  home "/" Home
component App
  action bad
    openWindow(path("home"), reuse="yes")
  view
    outlet
component Home
  view
    text "Home"
"#,
        ),
    ];

    for (expected_id, src) in cases {
        let err = contract::compile(src).expect_err(&format!("expected refusal {expected_id}"));
        let text = format!("{err:?}");
        assert!(
            text.contains(expected_id),
            "expected error `{expected_id}`, got: {text}"
        );
    }
}
