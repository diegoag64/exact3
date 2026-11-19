#[allow(dead_code)]
mod core {
    include!("core_host.rs");
    pub fn seeded() {
        let mut engine = run(Links::ALL);
        let table =
            std::fs::read(std::env::args().nth(2).expect("supply development sites")).unwrap();
        engine.development_sites(&table).unwrap();
    }

    #[cfg(exact_canvas_draw)]
    pub fn selected_drawing() {
        use exact_canvas_fixture::Rectangle;
        use exact_engine_carrier::{DrawCarrier, DrawWork};
        use exact_engine_interim::{Calling, Declared, Drawing};
        let path = std::env::args().nth(3).expect("supply the drawing plan");
        let bytes = std::fs::read(path).unwrap();
        let links = Interim::required_links(&bytes).unwrap();
        let core =
            Calling::<Declared>::new(&bytes, 8, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
        let mut engine = Drawing::new(
            core,
            exact_engine_api::DrawSession::new(8).advance(),
            &["rectangle"],
            2.,
        )
        .unwrap();
        engine.open("/").unwrap();
        let owner = std::thread::current().id();
        let (tell, hear) = std::sync::mpsc::channel();
        let carrier = DrawCarrier::start(
            move || Rectangle::new(owner),
            move |capability, reply| tell.send((capability, reply)).unwrap(),
        )
        .unwrap();
        let draw = engine.take_draws().unwrap().remove(0);
        carrier.post(DrawWork::Draw(draw)).unwrap();
        let (capability, reply) = hear
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(engine.deliver(&capability, reply), Verdict::Accepted);
        let publication = engine.take_canvas_revision().unwrap().unwrap();
        assert_eq!(publication.drawings.len(), 1);
    }
}
fn main() {
    core::seeded();
    #[cfg(exact_canvas_draw)]
    core::selected_drawing();
}
