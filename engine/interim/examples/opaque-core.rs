mod support;
use exact_engine_api::{Event, Verdict};
use exact_engine_interim::{Linked, Links, WALK};

fn main() {
    let (mut engine, revision) = support::open(Linked(Links::CORE, WALK));
    let node = support::node(&mut engine, "field");
    let text = "typed".to_string();
    let input = support::shown(&revision, node, Event::Text { node, text });
    assert_eq!(support::run(&mut engine, input), Verdict::Accepted);
    assert_eq!(engine.state(&["draft".into()]).unwrap(), ["\"typed\""]);
}
