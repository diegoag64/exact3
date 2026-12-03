//! The panel link's passes at boot (LLP 1190 C4).
use crate::*;

/// The family's recipe with `tabs` tabs, its tablist in order or reversed, with or without
/// `aria-selected`.
fn plan(tabs: usize, reversed: bool, selected: bool) -> exact_plan::Plan {
    contract::compile(&source(tabs, reversed, selected)).unwrap()
}

fn source(tabs: usize, reversed: bool, selected: bool) -> String {
    let mut s = String::from("routes nav\n");
    for t in 0..tabs {
        let url = if t == 0 {
            "/".to_owned()
        } else {
            format!("/t{t}")
        };
        s.push_str(&format!("  tab t{t} \"{url}\"\n"));
    }
    s.push_str("  notfound\ncomponent App\n  action pick(name: string)\n    nav = select(nav, name)\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\" position=\"relative\" width=320 height=480\n      row role=\"tablist\"\n");
    let order: Vec<usize> = match reversed {
        true => (0..tabs).rev().collect(),
        false => (0..tabs).collect(),
    };
    for t in order {
        let state = match selected {
            true => format!(" aria-selected=(nav.tab == \"t{t}\")"),
            false => String::new(),
        };
        s.push_str(&format!("        button role=\"tab\" aria-controls=\"panel-t{t}\"{state} press=pick(\"t{t}\")\n          text \"T{t}\"\n"));
    }
    s.push_str("      for tab in nav.tabs key=tab.name\n        column position=\"absolute\" inset=0 role=\"tabpanel\" id=`panel-${tab.name}`\n          for entry in tab.stack key=entry.id\n            column navigationKey=`${entry.id}` position=\"absolute\" inset=0\n              text `Panel ${entry.name}`\n");
    s
}

/// The passes of the boot's whole render, and the panels it leaves waiting.
fn boot_passes(p: &exact_plan::Plan) -> String {
    let links = Links {
        regions: Some(TAB_REGIONS),
        columns: Some(&TAB_COLUMNS),
        ..DYNAMIC
    };
    let s = boot_selected(p, 7, Default::default(), "/", 0., links).unwrap();
    let retained = s.retained();
    let line = retained.lines().find(|l| l.starts_with("panels waiting"));
    line.unwrap_or_else(|| panic!("{retained}")).to_owned()
}

/// Opened on the first route, a tablist with `aria-selected` makes the first panel in one
/// pass and a second finds it holds the route. A reversed one without makes the panels in
/// tab order, the last first, until the first holds it: one pass for each panel made and
/// one, never more than the panels and one, each checked before it renders.
#[test]
fn a_boot_renders_once_for_each_panel_it_makes_and_once_more() {
    for tabs in [2, 3, 5] {
        let waiting: Vec<String> = (1..tabs).map(|t| format!("\"/0:4:s:t{t}/0\"")).collect();
        let selected = boot_passes(&plan(tabs, false, true));
        assert_eq!(
            selected,
            format!("panels waiting [{}] whole in 2 passes", waiting.join(", "))
        );
        let reversed = boot_passes(&plan(tabs, true, false));
        assert_eq!(
            reversed,
            format!("panels waiting [] whole in {} passes", tabs + 1)
        );
        println!("{tabs} tabs: {selected}; reversed, unselected: {reversed}");
    }
}

/// The public region links hold the whole admission table: a session that is given
/// them beside the dynamic loader's boots a panel whose arm declares a row with no unit.
#[test]
fn a_panel_arm_may_declare_a_row_with_no_unit() {
    for row in [
        "content-visibility=\"auto\"",
        "contain-intrinsic-height=\"auto 36px\"",
    ] {
        let panel = format!("role=\"tabpanel\" {row}");
        let source = source(2, false, true).replace("role=\"tabpanel\"", &panel);
        assert!(source.contains(row));
        let passes = boot_passes(&contract::compile(&source).unwrap());
        assert_eq!(passes, boot_passes(&plan(2, false, true)), "{row}");
    }
}

/// A region makes nothing of a row with no unit that an arm declares, no key and no
/// value: its shape and its lowering allocate as they do for the arm without the row.
#[test]
fn a_region_makes_nothing_of_a_row_with_no_unit() {
    let arm = |row: &str| {
        let source = format!(
            "component App\n  state on = true\n  view\n    column\n      if on\n        view height=24{row}\n          text \"a\"\n"
        );
        contract::compile(&source).unwrap()
    };
    let regions = DYNAMIC.regions.unwrap();
    let work = |p: &exact_plan::Plan| {
        let shape = state::work_tests::allocations(|| {
            (regions.shape)(p, DYNAMIC.styles, DYNAMIC.columns).unwrap();
        });
        let lower = state::work_tests::allocations(|| {
            (regions.lower)(p, DYNAMIC.body, DYNAMIC.styles, DYNAMIC.columns).unwrap();
        });
        (shape, lower)
    };
    let bare = work(&arm(""));
    for row in [
        " content-visibility=\"auto\"",
        " contain-intrinsic-height=\"auto 36px\"",
    ] {
        assert_eq!(
            work(&arm(row)),
            bare,
            "{row}: allocations of shape and lowering"
        );
    }
}
