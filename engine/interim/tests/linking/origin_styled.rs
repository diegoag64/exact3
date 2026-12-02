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

/// The code only a delivered request's reply runs: the interim's landing and the runner's
/// fulfilment, append and tool step it calls, each as the type that defines it and its name.
const FULFILMENT: &[(&str, &str)] = &[
    ("exact_engine_interim::Interim", "land_reply"),
    ("exact_runner::runner::Runner", "fulfill_reported"),
    ("exact_runner::runner::Runner", "fulfill_now"),
    ("exact_runner::runner::Runner", "fulfill_inner"),
    ("exact_runner::runner::Runner", "append_request"),
    ("exact_runner::runner::Runner", "tool_step"),
];

/// The members of [`FULFILMENT`] that `demangled` defines as code, whatever the type's generic
/// arguments and with or without a local symbol's LLVM suffix; drop glue of their types and
/// closures are not members.
fn fulfilment(demangled: &str) -> Vec<(&'static str, &'static str)> {
    let code = |line| {
        let mut parts = str::splitn(line, 3, ' ');
        let kind = parts.nth(1).unwrap_or("");
        let name = parts.next().unwrap_or("");
        matches!(kind, "t" | "T" | "W").then_some(name)
    };
    let names: Vec<(&str, &str)> = demangled
        .lines()
        .filter_map(code)
        .filter_map(method)
        .collect();
    let defined = |member: &&(&str, &str)| names.contains(member);
    FULFILMENT.iter().filter(defined).copied().collect()
}

/// `<Type<Arguments>>::name`, with an optional ` (.llvm.N)` suffix, as `(Type, name)`; any
/// other symbol (a closure, a trait's method, drop glue) as nothing.
fn method(symbol: &str) -> Option<(&str, &str)> {
    let local = symbol.rsplit_once(" (.llvm.").filter(|(_, suffix)| {
        let digits = suffix.strip_suffix(')').unwrap_or("x");
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
    });
    let symbol = local.map_or(symbol, |(name, _)| name);
    let (path, name) = symbol.strip_prefix('<')?.rsplit_once(">::")?;
    let plain = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let ty = path.split_once('<').map_or(path, |(ty, _)| ty);
    let arguments = &path[ty.len()..];
    let generic = arguments.is_empty() || arguments.starts_with('<') && arguments.ends_with('>');
    (plain(name) && generic && !path.contains(" as ")).then_some((ty, name))
}

#[test]
fn the_fulfilment_check_counts_code_and_not_drop_glue_or_closures() {
    let code = "1000 t <exact_runner::runner::Runner<exact_engine_interim::Declared>>::fulfill_now";
    let land = "1001 t <exact_engine_interim::Interim>::land_reply";
    let glue = "1002 t core::ptr::drop_glue::<exact_runner::runner::Runner<exact_engine_interim::Declared>>::fulfill_now";
    let closure = "1003 t <exact_engine_interim::Interim>::land_reply::{closure#0}";
    let data = "1004 r <exact_engine_interim::Interim>::land_reply";
    let symbols = [code, land, glue, closure, data].join("\n");
    assert_eq!(fulfilment(&symbols), [FULFILMENT[0], FULFILMENT[2]]);
    assert!(fulfilment(&[glue, closure, data].join("\n")).is_empty());
    // A local symbol's LLVM suffix and a spelled-out generic argument name the same code.
    let suffixed = "1005 t <exact_engine_interim::Interim>::land_reply (.llvm.124)";
    let spelled =
        "1006 t <exact_engine_interim::Interim<exact_engine_interim::Declared>>::land_reply";
    for line in [suffixed, spelled] {
        assert_eq!(fulfilment(line), [FULFILMENT[0]], "{line}");
    }
    let other = "1007 t <exact_engine_interim::Interim>::deliver::{closure#0} (.llvm.124)";
    let glue =
        "1008 t core::ptr::drop_in_place::<exact_engine_interim::Interim>::land_reply (.llvm.9)";
    let shim = "1009 t <exact_runner::runner::Runner<D> as core::ops::Fn>::fulfill_now";
    assert!(fulfilment(&[other, glue, shim].join("\n")).is_empty());
}

/// Hello's session and Notebook with its notes in state, each over a run-time registry that
/// selects no reply entry and each linking the session surface (whose `deliver` is the door
/// a device host calls), link none of the fulfilment; Hello's also lends a live clock, as a
/// device session exports one. The seed, Hello over a registry that selects the requests row
/// and its reply entry, links every member and is refused.
#[test]
#[ignore = "builds Hello's and Notebook's sessions, optimized"]
fn a_session_whose_registry_selects_no_reply_entry_links_no_fulfilment() {
    let products = [
        "hello-session-host",
        "notebook-memory-styled-host",
        "hello-session-reply-seed",
    ];
    let (root, binaries) = release_examples("exact-engine-origin", &products);
    let output = tempfile::tempdir().unwrap();
    let out = output.path();
    let hello = root.join("apps/hello/app.contract");
    let hello_plan = out.join("hello.plan");
    std::fs::write(
        &hello_plan,
        contract::compile_path(&hello).unwrap().encode(),
    )
    .unwrap();
    std::fs::create_dir(out.join("memory")).unwrap();
    let source = out.join("memory/app.contract");
    std::fs::write(&source, MEMORY).unwrap();
    let memory_plan = out.join("memory.plan");
    let memory = contract::compile_path(&source).unwrap().encode();
    std::fs::write(&memory_plan, memory).unwrap();
    let [hello, memory, seed] = products.map(|name| {
        let plan = if name.contains("notebook") {
            &memory_plan
        } else {
            &hello_plan
        };
        let run = Command::new(&binaries[name]).arg(plan).output().unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{name}: {stderr}");
        let bytes = stripped_bytes(&binaries[name], &out.join(format!("{name}.stripped")));
        (bytes, demangled_symbols(&binaries[name]))
    });
    println!(
        "stripped: Hello's session {} B, Notebook's {} B, the seed {} B ({:+} over Hello's)",
        hello.0,
        memory.0,
        seed.0,
        seed.0 as i64 - hello.0 as i64,
    );
    assert_eq!(fulfilment(&hello.1), [], "Hello's session");
    assert_eq!(fulfilment(&memory.1), [], "Notebook's session");
    assert_eq!(
        fulfilment(&seed.1),
        FULFILMENT,
        "the seed links each member"
    );
    let members = FULFILMENT
        .iter()
        .map(|(ty, name)| format!("<{ty}>::{name}"));
    println!(
        "the seed is refused by:\n{}",
        members.collect::<Vec<_>>().join("\n")
    );
}
