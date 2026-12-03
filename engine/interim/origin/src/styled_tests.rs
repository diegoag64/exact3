use super::*;
use crate::development_tests::{compiled_from, origin, port, present, serve, typed, NOTES};
use exact_engine_interim::{Links, ReplyEntry, DEFAULT_VIEWPORT};

struct Styled;
impl StyledPlatform for Styled {
    fn measure(&self, _: &Measurement<'_>) -> Metrics {
        Metrics {
            width: 40.,
            height: 47.,
            baseline: 24.,
        }
    }
}

struct Plain;
impl Platform for Plain {
    fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: 35.,
            baseline: 24.,
        }
    }
}

/// Open, add a note, and give the height its row's text was laid out at.
fn added_height(open: impl FnOnce(&[u8]) -> Result<Collecting, String>) -> Result<f32, String> {
    let source = NOTES.replace(
        "            text n.title\n",
        "            column\n              text n.title testId=\"title\"\n",
    );
    let (_dir, app) = compiled_from(&source);
    let mut engine = open(&app.envelope)?;
    let mut port = port(&app);
    engine.open("/").map_err(|e| e.detail)?;
    present(&mut engine);
    serve(&mut engine, &mut port);
    typed(&mut engine, "alpha");
    serve(&mut engine, &mut port);
    let find = Question::Find {
        test_id: "title".into(),
    };
    let Ok(Answered::Node(Some(node))) = engine.sync(find) else {
        return Err("the added row is not shown".into());
    };
    let tables = engine.engine.walk().unwrap().ok_or("no resolved scene")?;
    let item = tables.items.iter().find(|item| item.node.node == node);
    Ok(item
        .ok_or("the row's text is not in the scene")?
        .node
        .height)
}

#[test]
fn the_styled_selected_origin_engine_shows_a_row_laid_out_by_the_styled_measure() {
    let selected = || {
        SelectedLinks::from_registry(
            Links::ALL.into(),
            Some(ReplyEntry::LINKED),
            Some(SelectedLinks::SEEK),
            Some(SelectedLinks::LIST_FEEDBACK),
        )
    };
    let styled = added_height(|envelope| {
        Collecting::from_styled_selected::<true>(
            envelope,
            7,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            selected(),
            CollectionLinks::FLAT,
            origin(),
        )
    });
    assert_eq!(styled, Ok(47.));
    // Seed: the unstyled sibling lays the row out by its own measure.
    let plain = added_height(|envelope| {
        Collecting::new(
            envelope,
            7,
            Box::new(Plain),
            DEFAULT_VIEWPORT,
            Links::ALL,
            origin(),
        )
    });
    assert_eq!(plain, Ok(35.));
    // A selection with no list is refused by name, by the inner plan's check as well.
    let core = SelectedLinks::from_registry(
        Links::from(exact_runner::RunnerLinks::CORE).into(),
        None,
        None,
        None,
    );
    let refused = added_height(|envelope| {
        Collecting::from_styled_selected::<true>(
            envelope,
            7,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            core,
            CollectionLinks::FLAT,
            origin(),
        )
    });
    assert!(
        refused.as_ref().is_err_and(|e| e.contains("missing links")),
        "{refused:?}"
    );
}

/// The collection plan's check, not the inner plan's, refuses a link only a write
/// argument needs: a title written from the frame's geometry. The inner plan alone
/// accepts the selection, the seed.
#[test]
fn a_link_only_a_write_argument_needs_refuses_the_styled_selected_origin_engine() {
    let (column, write) = ("    column\n      input", "notes.add(Note(title=draft))");
    assert_eq!(
        (NOTES.matches(column).count(), NOTES.matches(write).count()),
        (1, 1)
    );
    let framed = NOTES
        .replace(column, "    column id=\"box\"\n      input")
        .replace(
            write,
            "notes.add(Note(title=frame(\"box\").width.toString()))",
        );
    let (_dir, app) = compiled_from(&framed);
    let selected = |geometry| {
        let mut links = Links::ALL;
        links.runner.geometry = geometry;
        SelectedLinks::from_registry(
            links.into(),
            Some(ReplyEntry::LINKED),
            Some(SelectedLinks::SEEK),
            Some(SelectedLinks::LIST_FEEDBACK),
        )
    };
    let open = |links| {
        Collecting::from_styled_selected::<true>(
            &app.envelope,
            7,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            links,
            CollectionLinks::FLAT,
            origin(),
        )
    };
    assert_eq!(open(selected(Links::ALL.runner.geometry)).err(), None);
    let named = "missing links: geometry; supply these capability links";
    assert_eq!(open(selected(None)).err().as_deref(), Some(named));
    let opened = CollectionPlan::decode(&app.envelope, Admission::Open).unwrap();
    assert_eq!(selected(None).check(&opened), Err(named.into()));
    assert_eq!(selected(None).check(opened.plan()), Ok(()));
}
