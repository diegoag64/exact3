#[path = "support/scroll.rs"]
mod scroll;

fn main() {
    let mut links = exact_engine_interim::Links::CORE;
    links.lists = Some(&exact_runner::LISTS);
    use exact_engine_interim::SelectedLinks;
    scroll::run(
        links,
        None,
        Some(SelectedLinks::SEEK),
        Some(SelectedLinks::LIST_FEEDBACK),
    );
}
