//! The largest each size is inside four envelopes: a growing cell crosses inside an
//! envelope when the size at which it crosses the bound is at most the envelope's.
//!
//! The last is the property's (`1186/bounded-runs`, LLP 1186 §3.3): every size a
//! product can reach. A size that counts boxes, or things one box holds (children,
//! held boundaries, sibling overlays, styled spans, lines, runs, queued writes), is
//! at most the 65,536 slots of one core session; a tree is at most 1,024 levels deep;
//! a paragraph is at most 1,048,576 characters, and as many glyphs; a grid has at
//! most the 4,096 tracks its placement admits; and a tree has at most 1,000 column
//! containers, 10,000 column pieces, 1,000 floats, 1,000 roots and 10,000 `calc`
//! values. The property is required inside it, and what crosses past it is a limit.
//! The three before it are read beside it.
//!
//! A core session holds 65,536 slots in all (`engine/core/src/slot.rs`), so no parent
//! is wider, no tree deeper and no turn larger than that, and its plan's strings are
//! 64 MiB at most (`plan/src/strings.rs`). A row of a held boundary is two slots. The
//! core never queues a write: it edits inside a transaction.
//!
//! A large page is 10,000 children of one parent, 256 levels and one paragraph of
//! 1 MiB; a size the page does not state is taken as the children's (a box each) or
//! the paragraph's (a character each).
//!
//! The apps are the two the plan's milestone names, as their sources under `apps` lay
//! them out with the replies their own runs supply. Notes (`apps/notes`, two notes in
//! `data/notes.json`) reaches 11 boxes with a note open over the list, 3 children of
//! one parent, 4 levels and a text of 27 characters. The shop
//! (`apps/web-fixture/turn-shop`, one product in the reply its comparison supplies)
//! reaches 26 boxes on a product's route, 11 children of one parent, 6 levels and a
//! text of 7 characters. Each size below is the larger of the two.

pub const NAMES: [&str; 4] = ["core-session", "large-page", "apps", "product"];
/// The envelope whose sizes are read themselves, under the sizes the growth is read at.
pub const APPS: usize = 2;
/// The envelope the property is required in.
pub const PRODUCT: usize = 3;

const SLOTS: u64 = 65_536;
const LEVELS: u64 = 1_024;
const TRACKS: u64 = 4_096;
const STRINGS: u64 = 64 << 20;
const PAGE: u64 = 10_000;
const PARAGRAPH: u64 = 1 << 20;

const APP_BOXES: u64 = 26;
const APP_CHILDREN: u64 = 11;
const APP_DEPTH: u64 = 6;
const APP_CHARACTERS: u64 = 27;

/// The largest `axis` is inside envelope `envelope` of `NAMES`, or none where the
/// envelope has no input of that size.
pub fn limit(axis: &str, envelope: usize) -> Option<u64> {
    let family = axis.split(':').next().unwrap();
    let [product, core, page, apps] = match family {
        "floats" => [1_000, SLOTS, PAGE, APP_CHILDREN],
        // A styled span is an inline box.
        "children" | "grid-children" | "flex-children" | "flex-lines" | "inserted-boxes"
        | "fonts" => [SLOTS, SLOTS, PAGE, APP_CHILDREN],
        "refusal" if axis.ends_with("deep-chain") => [LEVELS, SLOTS, 256, APP_DEPTH],
        "refusal" => [SLOTS, SLOTS, PAGE, APP_CHILDREN],
        "depth" => [LEVELS, SLOTS, 256, APP_DEPTH],
        "chars" | "glyph-run" => [PARAGRAPH, STRINGS, PARAGRAPH, APP_CHARACTERS],
        // A line and a run are a character at the least, and things one box holds.
        "lines" | "shaping-runs" | "fallback-runs" => [SLOTS, STRINGS, PARAGRAPH, APP_CHARACTERS],
        "held-boundaries" | "sibling-overlays" => [SLOTS, SLOTS / 2, PAGE, APP_BOXES / 2],
        // Three slots a box: the box, the one above it and its leaf.
        "sparse-keys" => [SLOTS, SLOTS / 3, PAGE, APP_BOXES / 3],
        "roots" | "column-containers" => [1_000, SLOTS, PAGE, APP_BOXES],
        "column-pieces" => [PAGE, SLOTS, PAGE, APP_BOXES],
        // A style names its tracks and its calculations in the plan's strings, four
        // bytes a track and ten a calculation at the least.
        "grid-tracks" => [TRACKS, STRINGS / 4, PAGE, APP_BOXES],
        "calc-values" => [PAGE, STRINGS / 10, PAGE, APP_BOXES],
        "queued-writes" => return [None, Some(PAGE), None, Some(SLOTS)][envelope],
        _ => return None,
    };
    Some([core, page, apps, product][envelope])
}

#[test]
fn every_axis_has_its_limits() {
    for axis in super::worlds::AXES {
        for envelope in 0..NAMES.len() {
            // The core queues no write and neither app does: a product's job may.
            let queued = axis.name == "queued-writes";
            assert_eq!(
                limit(axis.name, envelope).is_none(),
                queued && envelope != 1 && envelope != PRODUCT
            );
        }
    }
    assert_eq!(limit("seeded", 0), None);
    assert_eq!(limit("depth", PRODUCT), Some(1_024));
    assert_eq!(limit("refusal:under-a-deep-chain", PRODUCT), Some(1_024));
    assert_eq!(limit("chars:long-word", PRODUCT), Some(1_048_576));
    assert_eq!(limit("fonts", PRODUCT), Some(65_536));
    assert_eq!(limit("grid-tracks", PRODUCT), Some(4_096));
}
