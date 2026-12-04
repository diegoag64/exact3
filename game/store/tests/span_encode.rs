//! Soundness & Miri verification for `Column::encode_span` and `Store::dirty_saved_pages`
//! (LLP 1183.019 A1).

use exact_game_data::{Data, DecodeError, Reader, SavedField, Shape, Writer};
use exact_game_store::{Class, Component, Kind, ListId, Listed, Store, Stored};
use std::panic::Location;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Val(u32);

impl Data for Val {
    fn encode(&self, w: &mut Writer) {
        w.u32(self.0);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self(r.u32()?))
    }
    fn shape() -> Shape {
        Shape::U32
    }
}
impl SavedField for Val {
    const INLINE: bool = true;
}
impl Component for Val {
    const ID: u64 = 0x51A0_0001;
    const LIST: ListId = ListId(0x51A0);
    const INDEX: u32 = 0;
    const CLASS: Class = Class::Saved;
    const LISTED: Listed = Listed::by_the_list_macro();
}
impl Stored for Val {}

#[test]
fn encode_span_and_dirty_pages_are_sound() {
    let kind = Kind::saved::<Val>(Val::ID, "Val", 64);
    let mut store = Store::new(64, vec![(Val::LIST, vec![kind])]);
    let mut entities = Vec::new();
    for i in 0..130u32 {
        entities.push(store.spawn(Val(i * 10)));
    }
    let rev0 = store.revision();
    // Mutate one row in page 0 and despawn an entire page (page 1: indices 64..128).
    store.get_mut::<Val>(entities[3]).unwrap().0 = 999;
    for &e in &entities[64..128] {
        assert!(store.despawn(e));
    }

    let dirty = store.dirty_saved_pages(&[0], rev0);
    assert_eq!(dirty.columns.len(), 1);
    assert!(dirty.columns[0].1.contains(&0));
    assert!(dirty.columns[0].1.contains(&1));
    assert!(!dirty.columns[0].1.contains(&2));

    let at = Location::caller();
    let mut w = Writer::new();
    assert!(store.columns()[0].encode_span(0, &mut w, at));
    assert!(!w.as_bytes().is_empty());
    // Page 1 was completely emptied: encode_span returns false and writes nothing.
    let mut empty_w = Writer::new();
    assert!(!store.columns()[0].encode_span(1, &mut empty_w, at));
    assert!(empty_w.as_bytes().is_empty());

    // Allocator spans also encode cleanly.
    let mut gw = Writer::new();
    let mut aw = Writer::new();
    assert!(store.encode_generations_span(0, &mut gw, at));
    assert!(store.encode_alive_span(0, &mut aw, at));
    assert!(!store.encode_alive_span(1, &mut Writer::new(), at));
}

#[test]
#[should_panic(expected = "cannot be saved")]
fn encode_span_refuses_active_write_hold() {
    let kind = Kind::saved::<Val>(Val::ID, "Val", 64);
    let mut store = Store::new(64, vec![(Val::LIST, vec![kind])]);
    let e = store.spawn(Val(1));
    let _write = store.get_mut::<Val>(e).unwrap();
    let mut w = Writer::new();
    let _ = store.columns()[0].encode_span(0, &mut w, Location::caller());
}
