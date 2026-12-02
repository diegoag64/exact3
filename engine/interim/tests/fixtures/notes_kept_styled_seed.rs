//! The styled kept host's seed (`tests/linking/kept.rs`): the same construction given a
//! constant full link set, list entries included, so the list commit and the kernel's staged
//! commit stay linked. The check must refuse it.
#![allow(dead_code)]
include!("notes_pair.rs");
include!("notes_kept.rs");
include!("notes_kept_styled.rs");

fn main() {
    let plan = input(1);
    let all = SelectedLinks::from_registry(
        Links::ALL.into(),
        Some(ReplyEntry::LINKED),
        Some(SelectedLinks::SEEK),
        Some(SelectedLinks::LIST_FEEDBACK),
    );
    let engine =
        Kept::from_kept_styled_selected::<true>(&plan, 7, Box::new(Styled), viewport(), all);
    kept(engine.unwrap());
}
