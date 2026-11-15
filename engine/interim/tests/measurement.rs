use exact_engine_api::*;
use exact_engine_interim::{Declared, Interim, DEFAULT_VIEWPORT};
use exact_kernel::{AxisOffer, Kernel, Offer, TextMeasureRequest, TextMeasurer, TextMetrics};
use exact_runner::{Outcome, Response, Runner};
use std::{cell::Cell, rc::Rc};

fn words(text: &str, size: f32, width: f32) -> Metrics {
    let mut line: f32 = 0.;
    let mut widest: f32 = 0.;
    let mut lines = 1.;
    for word in text.split_whitespace() {
        let word = word.len() as f32 * size;
        let space = if line == 0. { 0. } else { size };
        if line > 0. && line + space + word > width {
            widest = widest.max(line);
            line = word;
            lines += 1.;
        } else {
            line += space + word;
        }
    }
    Metrics {
        width: widest.max(line),
        height: lines * size,
        baseline: size,
    }
}
struct Host {
    seed: bool,
    narrow: Rc<Cell<usize>>,
}
impl Platform for Host {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        if width == 0. {
            self.narrow.set(self.narrow.get() + 1);
        }
        words(
            text,
            size,
            if self.seed && width == 0. {
                f32::INFINITY
            } else {
                width
            },
        )
    }
}
struct Oracle;
impl TextMeasurer for Oracle {
    fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
        let width = match r.width {
            AxisOffer::Definite(w) => w,
            AxisOffer::MinContent => 0.,
            AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|r| r.text.as_ref()).collect();
        let m = words(&text, r.runs[0].style.font_size, width);
        TextMetrics {
            width: m.width,
            height: m.height,
            first_baseline: Some(m.baseline),
            pending: false,
        }
    }
}
fn compare(seed: bool) {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let notes = contract::compile_path(&app.join("app.contract")).unwrap();
    let wrapping = contract::compile("component App\n  view\n    row width=100\n      text \"one two three\" flex-shrink=1\n      text \"four five\" flex-shrink=1\n").unwrap();
    let narrow = Rc::new(Cell::new(0));
    for (plan, url) in [(notes.clone(), "/"), (notes, "/notes/1"), (wrapping, "/")] {
        let v = DEFAULT_VIEWPORT;
        let mut e = Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Host {
                seed,
                narrow: narrow.clone(),
            }),
            v,
            exact_engine_interim::Links::ALL,
        )
        .unwrap();
        e.open(url).unwrap();
        let mut r = Runner::boot(
            plan,
            Declared,
            Kernel::new(Box::new(Oracle)),
            exact_runner::Viewport::sized(v.width as f64, v.height as f64),
            url,
        )
        .unwrap();
        for (work, raw) in e.take_work().into_iter().zip(r.take_requests()) {
            let file = if work.url.ends_with("/notes") {
                "notes.json"
            } else {
                "note-1.json"
            };
            let body = std::fs::read(app.join("data").join(file)).unwrap();
            assert_eq!(
                e.deliver(
                    &work.capability,
                    Reply::Response {
                        status: 200,
                        headers: vec![],
                        body: body.clone()
                    }
                ),
                Verdict::Accepted
            );
            r.fulfill(
                raw.ticket,
                Outcome::Response(Response {
                    status: 200,
                    headers: vec![],
                    body,
                }),
            )
            .unwrap();
            r.land_then();
        }
        r.set_root_font_size(v.font as f64).unwrap();
        for root in r.roots() {
            r.kernel_mut()
                .compute_layout(root, Offer::definite(v.width, v.height))
                .unwrap();
        }
        e.take_revision().unwrap().unwrap();
        let frames = |t: exact_scene::Tables| {
            t.items
                .into_iter()
                .map(|i| (i.node.node, i.node.x, i.node.y, i.node.width, i.node.height))
                .collect::<Vec<_>>()
        };
        let want = frames(exact_scene::walk(r.kernel(), &exact_scene::Facts::default()).unwrap());
        assert_eq!(frames(e.walk().unwrap().unwrap()), want, "{url}");
    }
    assert!(narrow.get() > 0, "the comparison exercised min-content");
}
#[test]
fn word_wrapping_matches_the_kernel_on_notes_and_a_shrinking_row() {
    compare(false);
}
#[test]
fn seeded_infinite_min_content_is_refused_by_the_frame_comparison() {
    assert!(std::panic::catch_unwind(|| compare(true)).is_err());
}
