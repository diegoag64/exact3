include!("notebook_host.rs");
use exact_engine_interim::{Calling, SelectedLinks};

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

fn run(collection: CollectionLinks) {
    let envelope = input(1);
    let plan = collection.decode(&envelope, Admission::Open).unwrap();
    let selection = collection.select(plan).unwrap();
    let links = SelectedLinks::from_registry(
        links().into(),
        None,
        None,
        Some(SelectedLinks::LIST_FEEDBACK),
    );
    let engine =
        Collecting::opened_selected(selection, 7, DEFAULT_VIEWPORT, origin(), |plan, opened| {
            links.check(opened)?;
            Calling::from_plan_selected::<true>(
                &plan.encode(),
                7,
                Box::new(Fixed),
                DEFAULT_VIEWPORT,
                links,
            )
        });
    drive(engine, &envelope, collection);
}
