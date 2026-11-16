//! Studio's four rows on the fixture and notes, through the built CLI.
mod support;
use std::path::Path;
use support::walk::interfaces::{self, FEED, NOTES};
use support::{exact, Scratch};

#[test]
fn feed_four_rows_engine() {
    let scratch = Scratch::new("feed-rows");
    let app = scratch.0.join("app");
    interfaces::feed(
        &app,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/feed"),
    );
    let result = interfaces::run_walk(&app, None, &FEED);
    let _ = exact(&app, &["close"]);
    eprintln!("feed engine four rows: {result:?}");
    assert_eq!(result, Ok(56));
}

#[test]
fn notes_four_rows_engine() {
    let scratch = Scratch::new("notes-rows");
    let app = scratch.0.join("app");
    support::copy_app(&app);
    interfaces::notes(&app);
    let result = interfaces::run_walk(&app, None, &NOTES);
    let _ = exact(&app, &["close"]);
    eprintln!("notes engine four rows: {result:?}");
    assert_eq!(result, Ok(16));
}

#[derive(Clone, Copy, Debug)]
enum Seed {
    Enclosing,
    LostToken,
    NoSource,
    LiteralToken,
    Keyless,
}

fn seeded(seed: Seed) -> String {
    let scratch = Scratch::new(&format!("rows-{seed:?}"));
    let app = scratch.0.join("app");
    interfaces::feed(
        &app,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/feed"),
    );
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    let result = interfaces::walk(&app, None, &FEED, |name, words| {
        let mut e = support::walk::run(&app, name, words)?;
        match (seed, name) {
            (Seed::Enclosing, "lookup inner line") => {
                // The source's root encloses the inner declaration, but did not make it.
                let parent = source.find("column\n").unwrap();
                let line = source[..parent].bytes().filter(|b| *b == b'\n').count() + 1;
                let position = format!("app.contract:{line}:5");
                let enclosing =
                    support::walk::run(&app, "seed enclosing lookup", &["provenance", &position])?;
                e["result"]["nodes"] = enclosing["result"]["nodes"].clone();
            }
            (Seed::LostToken, "reopen token") => {
                // The real engine presents the edit, then the reopen loses it.
                support::walk::run(
                    &app,
                    "seed lost token",
                    &["set-token", "feed.ink", "--value", "#1d4ed8"],
                )?;
            }
            (Seed::NoSource, "set typed style") => {
                // Leave the real page changed, but undo the source write.
                std::fs::write(app.join("app.contract"), &source).unwrap();
            }
            (Seed::LiteralToken, "inspect origins") => {
                let styles = e["result"]["styles"].as_array_mut().unwrap();
                styles
                    .iter_mut()
                    .find(|s| s["property"] == "text_color")
                    .unwrap()["origin"] = json!({"kind":"literal"});
            }
            (Seed::Keyless, "lookup entry") if words.contains(&"lookup") => {
                // The page's answer before it read row keys: both rows' nodes look alike.
                for node in e["result"]["nodes"].as_array_mut().unwrap() {
                    node["keys"] = json!(null);
                }
            }
            _ => {}
        }
        Ok(e)
    });
    let _ = exact(&app, &["close"]);
    result.unwrap_err().0
}

use serde_json::json;

#[test]
fn seeded_lookup_returns_the_enclosing_node_for_an_inner_line() {
    assert_eq!(seeded(Seed::Enclosing), "lookup inner line");
}
#[test]
fn seeded_token_shows_but_is_lost_on_reopen() {
    assert_eq!(seeded(Seed::LostToken), "token kept on reopen");
}
#[test]
fn seeded_typed_edit_changes_the_page_but_not_the_source() {
    assert_eq!(seeded(Seed::NoSource), "typed source diff");
}
#[test]
fn seeded_inspect_reports_a_tokens_value_with_a_literal_origin() {
    assert_eq!(seeded(Seed::LiteralToken), "inspect origins");
}

#[test]
fn seeded_lookup_that_cannot_tell_two_rows_apart() {
    assert_eq!(seeded(Seed::Keyless), "lookup entry");
}

#[test]
fn seeded_walk_surface_refuses_absent_and_duplicate_anchors() {
    for repeat in [0, 2] {
        let scratch = Scratch::new(&format!("anchor-{repeat}"));
        let original = scratch.0.join("original");
        std::fs::create_dir_all(&original).unwrap();
        std::fs::write(original.join("app.contract"), "    column\n".repeat(repeat)).unwrap();
        let app = scratch.0.join("app");
        assert!(std::panic::catch_unwind(|| interfaces::feed(&app, &original)).is_err());
    }
}

#[test]
fn seeded_inspection_surfaces_refuse_missing_and_repeated_text_anchors() {
    for repeat in [0, 2] {
        let scratch = Scratch::new(&format!("text-anchor-{repeat}"));
        let original = scratch.0.join("original");
        std::fs::create_dir_all(&original).unwrap();
        let count = "      text `${feed.length}` testId=\"count\"\n";
        std::fs::write(
            original.join("app.contract"),
            format!(
                "component App\n  view\n    column\n{}",
                count.repeat(repeat)
            ),
        )
        .unwrap();
        assert!(
            std::panic::catch_unwind(|| interfaces::feed(&scratch.0.join("app"), &original))
                .is_err()
        );
        std::fs::write(
            original.join("app.contract"),
            "h1 \"Page not found\"\n".repeat(repeat),
        )
        .unwrap();
        assert!(std::panic::catch_unwind(|| interfaces::notes(&original)).is_err());
    }
}
