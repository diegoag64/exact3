#[path = "support/scroll.rs"]
mod scroll;

fn main() {
    use exact_engine_interim::{Links, ReplyEntry, SelectedLinks};

    scroll::run(
        Links::ALL,
        Some(ReplyEntry::LINKED),
        Some(SelectedLinks::SEEK),
        Some(SelectedLinks::LIST_FEEDBACK),
    );
}
