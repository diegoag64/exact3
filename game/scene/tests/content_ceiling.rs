use exact_game_core::{authoring, data, *};
use exact_game_scene::{Bundle, Scenes, Schema, Table, FORMAT, HELD};

#[derive(Clone, Data)]
struct Bytes {
    #[data(owned)]
    body: Vec<u8>,
}
struct Rows;
impl authoring::Authored for Rows {
    fn list(to: &mut impl authoring::Listing) {
        to.rows::<Bytes>();
    }
}
struct Build;
impl Game for Build {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_scene::list())
            .supplied::<Scenes>(exact_game_scene::resolve::<Rows>)
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
#[test]
fn the_largest_legal_scene_bundle_starts_a_world() {
    let row = data::record_id(&Bytes::shape());
    let mut shape = data::Writer::new();
    Bytes::shape().encode(&mut shape);
    let mut bundle = Bundle {
        format: FORMAT,
        hz: 60,
        schemas: vec![Schema {
            id: row,
            shape: shape.into_bytes(),
        }],
        parts: vec![],
        tables: vec![Table {
            row,
            keys: vec![1],
            at: vec![0],
            order: vec![0],
            rows: data::encode(&Bytes { body: vec![] }),
        }],
    };
    let overhead = data::encode(&bundle).len();
    bundle.tables[0].rows = data::encode(&Bytes {
        body: vec![0; HELD - overhead],
    });
    let bytes = data::encode(&bundle);
    assert_eq!(bytes.len(), HELD);
    drop(bundle);
    let source = Content::default();
    let digest = source.add(bytes);
    let sim = Sim::new_with::<Build>((), 0, Identity::default(), &source, &[(Scenes::ID, digest)])
        .unwrap();
    assert_eq!(
        sim.world().resource::<Scenes>().bundle().tables[0]
            .rows
            .len(),
        HELD - overhead + 4
    );
}
