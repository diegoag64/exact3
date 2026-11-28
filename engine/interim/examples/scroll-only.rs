#[path = "support/scroll.rs"]
mod scroll;

fn main() {
    scroll::run(exact_engine_interim::Links::CORE, None, None, None);
}
