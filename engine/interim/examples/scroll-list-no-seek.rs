#[path = "support/scroll.rs"]
mod scroll;

fn main() {
    let mut links = exact_engine_interim::Links::CORE;
    links.lists = Some(&exact_runner::LISTS_WITHOUT_SEEK);
    scroll::run(
        links,
        None,
        None,
        Some(exact_engine_interim::SelectedLinks::LIST_FEEDBACK),
    );
}
