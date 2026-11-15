#[allow(dead_code)]
mod core {
    include!("core_host.rs");
    pub fn seeded() {
        let mut engine = run(Links::ALL);
        let table =
            std::fs::read(std::env::args().nth(2).expect("supply development sites")).unwrap();
        engine.development_sites(&table).unwrap();
    }
}
fn main() {
    core::seeded();
}
