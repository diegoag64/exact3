#[allow(dead_code)]
mod core {
    include!("core_host.rs");
    pub fn seeded() {
        run(Links::ALL);
    }
}
fn main() {
    core::seeded();
}
