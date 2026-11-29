//! Notes on the current engine with the links an Apple archive with requests selects (every
//! link, its checked router and the walking publisher), by `notes_core`'s recipe: decode, construct,
//! open, answer the list request with three notes, then take and acknowledge every
//! revision. With `EXACT_NOTES_ROWS` it answers with that many notes and holds the
//! engine alive, for a peak-memory reading.
use exact_engine_api::{Acknowledgement, Engine, Metrics, Reply, StyledPlatform, Viewport};
use exact_engine_interim::{checked_router, Interim, Linked, Links, WALK};

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let size = r.runs[0].style.font_size;
        Metrics::new(size * r.runs[0].text.len() as f32 / 2., size, size * 0.75)
    }
}

fn list(n: usize) -> Vec<u8> {
    let rows: Vec<String> = (1..=n)
        .map(|id| format!(r#"{{"id":{id},"title":"Note {id}"}}"#))
        .collect();
    format!("[{}]", rows.join(",")).into_bytes()
}

pub fn main() {
    let n = std::env::var("EXACT_NOTES_ROWS").map_or(3, |v| v.parse().unwrap());
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/notes.plan"));
    let viewport = Viewport {
        width: 320.,
        height: 640.,
        font: 16.,
    };
    let links = Links {
        router: Some(checked_router),
        ..Links::ALL
    };
    let links = Linked(links, WALK).into();
    let plan = std::hint::black_box(&bytes[..]);
    let mut engine =
        Interim::from_styled_plan_selected::<false>(plan, 1, Box::new(Fixed), viewport, links)
            .unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let work = engine.take_work().pop().unwrap();
    let body = std::hint::black_box(list(n));
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body,
    };
    engine.deliver(&work.capability, reply);
    while let Some(r) = engine.take_revision().unwrap() {
        let h = r.header;
        std::hint::black_box(&r);
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation));
    }
    std::hint::black_box(&engine);
}
