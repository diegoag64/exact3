#[allow(dead_code)]
mod support;

use exact_engine_api::{Acknowledgement, Engine, Event, Verdict};
use exact_engine_images::Imaged;
use exact_engine_interim::{checked_router, Linked, Links, RECEIPTS};

fn main() {
    let mut links = Links::CORE;
    links.router = Some(checked_router);
    let mut engine = support::engine(Linked(links, RECEIPTS));
    let home = support::node(&mut engine, "home");
    let push = support::node(&mut engine, "push");
    let mut image = Imaged::new(engine, 7).unwrap();

    let revision = image.take_revision().unwrap().unwrap();
    let h = revision.header;
    assert_eq!(
        image.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    assert_eq!(image.post(Event::Press { node: home }), Verdict::Queued);
    assert_eq!(image.run(), Verdict::Accepted);
    assert_eq!(image.post(Event::Press { node: push }), Verdict::Queued);
    assert_eq!(image.run(), Verdict::Accepted);

    let revision = image.take_revision().unwrap().unwrap();
    let h = revision.header;
    assert_eq!(
        image.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    assert_eq!(image.url(), "/detail");
    assert_eq!(image.state(&["presses".into()]).unwrap(), ["1"]);
}
