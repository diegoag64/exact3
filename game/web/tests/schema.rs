//! The page schema printer, which the library builds natively only.
#![cfg(not(target_arch = "wasm32"))]
use exact_game_core::data::{fnv1a, Field, Record, Shape};
use exact_game_core::{
    components, Data, Game, Input, PagedDifference, PagedMap, PagedResource, Registration, World,
};

#[derive(Clone, Default, PartialEq, Data)]
struct MapA(PagedMap<u32, u32>);
impl PagedResource for MapA {
    fn paged_hash(&self, cached: bool) -> u64 {
        self.0.digest(cached)
    }
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        self.0.first_difference(&other.0, vec![0])
    }
}

#[derive(Clone, Default, PartialEq, Data)]
struct MapB(PagedMap<u64, u8>);
impl PagedResource for MapB {
    fn paged_hash(&self, cached: bool) -> u64 {
        self.0.digest(cached)
    }
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        self.0.first_difference(&other.0, vec![0])
    }
}

components! { resources: [MapA, MapB] }

struct MultiMapGame;
impl Game for MultiMapGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .hz(60)
            .list(list())
            .paged::<MapA>()
            .paged::<MapB>()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "schema.seeded_clash")]
struct ClashA {
    a: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "schema.seeded_clash")]
struct ClashB {
    a: u32,
    b: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct ClashArgs {
    first: ClashA,
    second: ClashB,
}

struct SeededClashGame;
impl Game for SeededClashGame {
    type Args = ClashArgs;
    fn registration() -> Registration {
        Registration::new().hz(60)
    }
    fn setup(_: &mut World, _: &ClashArgs) {}
    fn tick(_: &mut World, _: &Input, _: &ClashArgs) {}
}

/// A record named as the paged map's entry, under its id, with other fields:
/// an unrelated type, not one of the maps' entries.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct UnrelatedEntry(u8);
impl Data for UnrelatedEntry {
    fn encode(&self, w: &mut exact_game_core::data::Writer) {
        self.0.encode(w);
    }
    fn decode(
        r: &mut exact_game_core::data::Reader,
    ) -> Result<Self, exact_game_core::data::DecodeError> {
        u8::decode(r).map(Self)
    }
    fn shape() -> Shape {
        Shape::Record(Record {
            id: fnv1a(b"exact.paged.entry"),
            name: "Entry",
            fields: vec![Field {
                tag: 0,
                name: "unrelated",
                shape: Shape::U8,
                default: None,
            }],
            retired: exact_game_core::data::Retired::default(),
        })
    }
}

struct EntryClashGame;
impl Game for EntryClashGame {
    type Args = UnrelatedEntry;
    fn registration() -> Registration {
        MultiMapGame::registration()
    }
    fn setup(_: &mut World, _: &UnrelatedEntry) {}
    fn tick(_: &mut World, _: &Input, _: &UnrelatedEntry) {}
}

/// Each paged map is named under the resource that owns it, and its entry
/// under that map; a record outside any map that takes the entry's name and id
/// is refused as any collision is.
#[test]
fn each_paged_map_is_named_by_its_owner_and_an_unrelated_entry_is_refused() {
    let out = exact_game_web::schema::render::<MultiMapGame>(7).unwrap();
    let map = format!("/{:#018x}\":\"PagedMap\"", fnv1a(b"exact.paged.map"));
    let entry = format!("/{:#018x}\":\"Entry\"", fnv1a(b"exact.paged.entry"));
    assert_eq!(
        out.matches(&map).count(),
        2,
        "one map row per owner:\n{out}"
    );
    assert_eq!(
        out.matches(&entry).count(),
        2,
        "one entry row per map:\n{out}"
    );
    let refused = exact_game_web::schema::render::<EntryClashGame>(7).unwrap_err();
    assert!(
        refused.contains("two types named `Entry` have one id"),
        "{refused}"
    );
}

#[test]
fn render_accepts_multiple_paged_maps_and_rejects_seeded_collision() {
    let out =
        exact_game_web::schema::render::<MultiMapGame>(7).expect("multiple PagedMap must succeed");
    let expected_cmd = format!(
        "export const developmentCommands = [{:?}];",
        exact_game_core::development::PREFIX
    );
    assert!(out.contains(&expected_cmd), "got:\n{out}");
    assert!(out.contains("export const tickRate = 60;"));
    assert!(out.contains("export const seed = 7n;"));
    assert!(out.contains("\"PagedMap\""));
    assert!(out.contains("\"Entry\""));

    // Seeded defect: two distinct non-container records sharing one wire name/id must fail.
    let err = exact_game_web::schema::render::<SeededClashGame>(7)
        .expect_err("colliding wire names with different shapes must be refused");
    assert!(
        err.contains("schema.seeded_clash"),
        "expected colliding type name in error, got: {err}"
    );
}
