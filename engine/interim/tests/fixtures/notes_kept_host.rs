//! Notes over the kept source, for the kept allowance (`tests/linking/kept.rs`), constructed
//! with Notes' registry selection: it boots with the image its second argument names, if any,
//! and writes the image `take_kept` gives after the URL line.
include!("notes_pair.rs");
include!("notes_kept.rs");

fn main() {
    let plan = input(1);
    kept(Kept::from_kept_selected(&plan, 7, platform(), viewport(), selected()).unwrap());
}
