mod support;
use exact_engine_api::{Event, Verdict};
use exact_engine_interim::{checked_router, Linked, Links, RECEIPTS};

fn main() {
    let mut links = Links::CORE;
    links.router = Some(checked_router);
    let (mut engine, revision) = support::open(Linked(links, RECEIPTS));
    let home = support::node(&mut engine, "home");
    let push = support::node(&mut engine, "push");
    let press = support::shown(&revision, home, Event::Press { node: home });
    assert_eq!(support::run(&mut engine, press.clone()), Verdict::Accepted);
    assert_eq!(
        support::run(&mut engine, Event::Press { node: push }),
        Verdict::Accepted
    );
    assert_eq!(support::run(&mut engine, press), Verdict::Dropped);
    assert_eq!(engine.state(&["presses".into()]).unwrap(), ["1"]);
}
