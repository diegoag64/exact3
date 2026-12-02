//! The kept allowance's seed (`tests/linking/kept.rs`): Notes over the kept source, built by
//! a constructor that derives the runner's entries from links it cannot see, so the list
//! entry, the list commit and the kernel's staged commit stay linked. The check must refuse
//! it.
include!("notes_pair.rs");
include!("notes_kept.rs");

fn main() {
    let plan = input(1);
    let links = std::hint::black_box(links());
    kept(Kept::from_kept_plan(&plan, 7, platform(), viewport(), links).unwrap());
}
