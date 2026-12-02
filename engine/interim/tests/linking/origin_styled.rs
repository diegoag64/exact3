//! Notebook over its origin collection measured by a styled platform, constructed through
//! `Collecting::from_styled_selected` over Notebook's registry selection, against the same
//! host through `Collecting::new`. Notebook's registry selects a list without seek and no
//! request, so the styled product links neither the seek driver nor request settlement; the
//! seed, given a constant full link set, links both and is refused.
use super::super::kept::{added_symbols, release_examples};
use super::super::{demangled_symbols, stripped_bytes};
use std::process::Command;

/// What only a selection of seek or of requests links: the seek driver's entry and request
/// settlement.
const UNSELECTED: &[&str] = &["::drive_seek", "::append_request"];

/// The lines of `demangled` that name an entry Notebook's registry does not select.
fn unselected(demangled: &str) -> Vec<&str> {
    let named = |line: &&str| UNSELECTED.iter().any(|name| line.contains(name));
    demangled.lines().filter(named).collect()
}

#[test]
fn the_unselected_check_names_the_seek_driver_and_request_settlement() {
    let seek =
        "1000 t <exact_runner::runner::Runner<exact_engine_origin::OriginSource>>::drive_seek";
    let request = "1001 t <exact_runner::runner::Runner<_>>::append_request";
    let list = "1002 t <exact_runner::runner::Runner<_>>::apply_list_feedback";
    let symbols = format!("{seek}\n{request}\n{list}");
    assert_eq!(unselected(&symbols), [seek, request]);
    assert_eq!(unselected(list), Vec::<&str>::new());
}

/// Each product opens Notebook's list, adds a note, opens it and prints the title it opened
/// with; all three print the same. The styled product links neither unselected entry and
/// prints its stripped size beside the unstyled one's, with the symbols it adds.
#[test]
#[ignore = "builds Notebook over its origin collection, styled and unstyled, optimized"]
fn notebook_over_the_styled_origin_engine_links_no_unselected_entry() {
    let products = [
        "notebook-origin-host",
        "notebook-origin-styled-host",
        "notebook-origin-styled-seed",
    ];
    let (root, binaries) = release_examples("exact-engine-origin", &products);
    let output = tempfile::tempdir().unwrap();
    let out = output.path();
    let notebook = root.join("apps/notebook/app.contract");
    let app = contract::compile_path_collection_mapped(&notebook).unwrap();
    let envelope = out.join("notebook.envelope");
    std::fs::write(&envelope, &app.envelope).unwrap();
    let shown = products.map(|name| {
        let run = Command::new(&binaries[name]).arg(&envelope).output();
        let run = run.unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{name}: {stderr}");
        String::from_utf8(run.stdout).unwrap()
    });
    assert!(shown[0].contains("\"a\""), "the opened note: {}", shown[0]);
    assert_eq!(shown, [0, 0, 0].map(|_| shown[0].clone()));
    let [unstyled, styled, seed] = products.map(|name| {
        let bytes = stripped_bytes(&binaries[name], &out.join(format!("{name}.stripped")));
        (bytes, demangled_symbols(&binaries[name]))
    });
    let added = added_symbols(&unstyled.1, &styled.1);
    let seeded = added_symbols(&styled.1, &seed.1);
    println!(
        "Notebook origin stripped: new {} B, styled selected {} B ({:+}), seed {} B ({:+} over styled); the styled adds {} symbols, the seed {}:\n{}",
        unstyled.0,
        styled.0,
        styled.0 as i64 - unstyled.0 as i64,
        seed.0,
        seed.0 as i64 - styled.0 as i64,
        added.len(),
        seeded.len(),
        added.join("\n"),
    );
    assert_eq!(unselected(&unstyled.1), Vec::<&str>::new());
    assert_eq!(unselected(&styled.1), Vec::<&str>::new());
    let refused = unselected(&seed.1);
    assert!(!refused.is_empty(), "the seed links no unselected entry");
    println!("the seed is refused by:\n{}", refused.join("\n"));
}

/// The runner's router, which only a selected router row links: code its module defines,
/// not the drop glue of its types that every product holds.
const ROUTER: &str = "exact_runner::runner::router::";

/// How many symbols of `demangled` are code the router module defines.
fn routed(demangled: &str) -> usize {
    let name = |line: &str| line.splitn(3, ' ').nth(2).unwrap_or("").to_owned();
    let defined = |line: &&str| name(line).trim_start_matches('<').starts_with(ROUTER);
    demangled.lines().filter(defined).count()
}

#[test]
fn the_router_check_counts_router_code_and_not_drop_glue_of_its_types() {
    let code = "1000 t exact_runner::runner::router::routing";
    let method = "1001 t <exact_runner::runner::router::RouterContext as Routing>::commit";
    let glue = "1002 t core::ptr::drop_glue::<Option<exact_runner::runner::router::RouterChange>>";
    assert_eq!(routed(&format!("{code}\n{method}\n{glue}")), 2);
    assert_eq!(routed(glue), 0);
}

/// Notebook with its notes in state: the origin Notebook's view and actions over a list.
const MEMORY: &str = r#"shape Note
  id: string
  title: string

component Notebook
  state notes: Note[] = []
  state next = 1
  state draft = ""
  state opened = ""
  state title = ""
  action typeDraft(v: string)
    draft = v
  action add
    notes = notes.concat([Note(id=`${next}`, title=draft)])
    next = next + 1
  action open(n: Note)
    opened = n.id
    title = n.title
  action typeTitle(v: string)
    title = v
  action save
    notes = notes.map(n => n.id == opened ? Note(id=n.id, title=title) : n)
  action done
    opened = ""
  view
    column gap=8
      if opened == ""
        input value=draft input=typeDraft aria-label="New note" testId="draft"
        button "Add note" press=add testId="add"
      if opened != ""
        input value=title input=typeTitle aria-label="Title" testId="title"
        button "Save" press=save testId="save"
        button "Done" press=done testId="done"
      list virtualized=true height=384 estimated-item-height=48 testId="notes"
        for n in notes key=n.id
          row height=48 testId=`row-${n.id}`
            button press=open(n) appearance="none" testId=`open-${n.title}`
              text n.title
"#;

/// Notebook over its origin collection and Notebook with its notes in state, each over a
/// registry filled at run time with the same rows (a list without seek) and each linking the
/// session surface, drive alike; the origin session links no router, and the seed, whose
/// registry selects the router row, does and is refused.
#[test]
#[ignore = "builds Notebook in memory and over its origin collection, optimized"]
fn the_origin_notebook_session_links_no_router_its_registry_does_not_select() {
    let products = [
        "notebook-memory-styled-host",
        "notebook-origin-session",
        "notebook-origin-session-seed",
    ];
    let (root, binaries) = release_examples("exact-engine-origin", &products);
    let output = tempfile::tempdir().unwrap();
    let out = output.path();
    let notebook = root.join("apps/notebook/app.contract");
    let app = contract::compile_path_collection_mapped(&notebook).unwrap();
    let envelope = out.join("notebook.envelope");
    std::fs::write(&envelope, &app.envelope).unwrap();
    std::fs::create_dir(out.join("memory")).unwrap();
    let source = out.join("memory/app.contract");
    std::fs::write(&source, MEMORY).unwrap();
    let plan = out.join("memory.plan");
    std::fs::write(&plan, contract::compile_path(&source).unwrap().encode()).unwrap();
    let shown = products.map(|name| {
        let input = if name.contains("memory") {
            &plan
        } else {
            &envelope
        };
        let run = Command::new(&binaries[name]).arg(input).output().unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{name}: {stderr}");
        String::from_utf8(run.stdout).unwrap()
    });
    assert!(shown[0].contains("\"a\""), "the opened note: {}", shown[0]);
    assert_eq!(shown, [0, 0, 0].map(|_| shown[0].clone()));
    let [memory, origin, seed] = products.map(|name| {
        let bytes = stripped_bytes(&binaries[name], &out.join(format!("{name}.stripped")));
        (bytes, demangled_symbols(&binaries[name]))
    });
    println!(
        "Notebook session stripped: in memory {} B, origin {} B ({:+}), seed {} B ({:+})",
        memory.0,
        origin.0,
        origin.0 as i64 - memory.0 as i64,
        seed.0,
        seed.0 as i64 - origin.0 as i64,
    );
    assert_eq!(
        routed(&memory.1),
        0,
        "the in-memory session links the router"
    );
    assert_eq!(routed(&origin.1), 0, "the origin session links the router");
    assert!(routed(&seed.1) > 0, "the seed links no router");
    println!("the seed is refused by {} router symbols", routed(&seed.1));
}
