//! Notes over the kept source measured by a styled platform (`tests/linking/kept.rs`),
//! constructed with Notes' registry selection through `Interim::from_kept_styled_selected`.
#![allow(dead_code)]
include!("notes_pair.rs");
include!("notes_kept.rs");
include!("notes_kept_styled.rs");

fn main() {
    let plan = input(1);
    let engine =
        Kept::from_kept_styled_selected::<true>(&plan, 7, Box::new(Styled), viewport(), selected());
    kept(engine.unwrap());
}
