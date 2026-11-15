use exact_kernel::{Kernel, Offer};
use exact_runner::{DataError, DataSource, Runner};
use exact_scene::{Facts, Producer, Snapshot};
use std::path::Path;

struct NoData;
impl DataSource for NoData {
    fn query(
        &mut self,
        name: &str,
        _: &[exact_plan::Value],
    ) -> Result<exact_plan::Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}
fn boot(path: &str) -> Runner<NoData> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path);
    let plan = contract::compile_path(&path).expect("fixture compiles");
    let mut runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for root in runner.roots() {
        runner
            .kernel_mut()
            .compute_layout(root, Offer::definite(390., 844.))
            .unwrap();
    }
    runner
}
fn whole(kernel: &Kernel) -> exact_scene::Revision {
    Producer::new(1, 1)
        .unwrap()
        .publish(kernel, &Facts::default())
        .unwrap()
        .unwrap()
}
#[test]
fn reads_the_paint_order_fixtures() {
    for path in [
        "contract/corpus/z-index.contract",
        "contract/corpus/sticky.contract",
    ] {
        let runner = boot(path);
        let r = whole(runner.kernel());
        let mut s = Snapshot::default();
        s.apply(&r).unwrap();
        if path.contains("z-index") {
            assert!(exact_painted::read(&s)
                .unwrap_err()
                .contains("publish text placement"));
        } else {
            exact_painted::read(&s).unwrap();
        }
    }
}
#[test]
fn snapshot_bytes() {
    let runner = boot("apps/hello/app.contract");
    assert_eq!(whole(runner.kernel()).size(), 115);
    println!("hello whole bytes {}", whole(runner.kernel()).size());
    let mut e = exact_engine_interim::Interim::new(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/app.contract"),
        1,
    )
    .unwrap();
    use exact_engine_api::*;
    e.open("/").unwrap();
    let work = e.take_work();
    let body =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/data/notes.json"))
            .unwrap();
    e.deliver(
        &work[0].capability,
        Reply::Response {
            status: 200,
            headers: vec![],
            body,
        },
    );
    let r = e.take_revision().unwrap().unwrap();
    assert!(
        r.size() <= 431,
        "notes snapshot exceeds its measured ceiling"
    );
    println!(
        "notes Paint={} PaintOrder={} TextColour={}",
        r.paints.len() * std::mem::size_of::<exact_scene::Paint>(),
        r.stacking.len() * std::mem::size_of::<exact_scene::PaintOrder>(),
        r.colours.len() * std::mem::size_of::<exact_scene::TextColour>()
    );
    println!(
        "notes whole bytes {} nodes {} text {} fonts {} labels {} entries {} utf8 {} children {}",
        r.size(),
        r.nodes.len() * 40,
        r.texts.len() * 12,
        r.fonts.len() * 8,
        r.labels.len() * 12,
        r.entries.len() * 32,
        r.utf8.len(),
        r.children.len() * 4
    );
}

#[test]
fn notes_tables_measurement() {
    use support::*;
    let mut runner = boot("apps/notes/app.contract");
    let mut visits = runner.take_router_change().unwrap().visits;
    reply(&mut runner, "list", "notes.json");
    for detail in [false, true] {
        if detail {
            press(&mut runner, "row-2");
            visits = runner.take_router_change().unwrap().visits;
            reply(&mut runner, "detail", "note-2.json");
        }
        let r = Producer::new(1, 1)
            .unwrap()
            .publish(
                runner.kernel(),
                &Facts {
                    visits: &visits,
                    ..Facts::default()
                },
            )
            .unwrap()
            .unwrap();
        assert!(r.size() <= if detail { 721 } else { 431 });
        assert!(r.clips.is_empty());
        println!("{} total={} header={} nodes={} text={} fonts={} labels={} entries={} paint={} order={} colours={} clips={} utf8={} children={}",
            if detail { "detail" } else { "list" }, r.size(), std::mem::size_of::<exact_scene::Header>(),
            r.nodes.len()*40, r.texts.len()*12, r.fonts.len()*8, r.labels.len()*12,
            r.entries.len()*32, r.paints.len()*92, r.stacking.len()*24, r.colours.len()*12, r.clips.len()*20,
            r.utf8.len(), r.children.len()*4);
    }
}
mod support;
