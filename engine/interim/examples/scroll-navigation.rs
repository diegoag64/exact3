#[path = "support/scroll.rs"]
mod scroll;

fn main() {
    let mut links = exact_engine_interim::Links::CORE;
    links.router = Some(exact_engine_interim::checked_router);
    scroll::run(links, None, None, None);
}
