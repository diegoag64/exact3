use exact_game_data::{Data, DecodeError, Reader, Shape, Shared, Writer};
use exact_game_store::*;
use std::panic::Location;

#[derive(Clone)]
struct Blob(Shared<String>);
impl Data for Blob {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Shared::decode(r).map(Self)
    }
    fn shape() -> Shape {
        Shared::<String>::shape()
    }
}
impl Component for Blob {
    const ID: u64 = 1;
    const LIST: ListId = ListId(1);
    const INDEX: u32 = 0;
    const CLASS: Class = Class::Saved;
    const LISTED: Listed = Listed::by_the_list_macro();
}
impl Stored for Blob {}

pub fn hash_large_shared_rows() {
    hash_rows(512, 8 * 1024 * 1024);
    hash_rows(64, 64 * 1024 * 1024);
}

fn hash_rows(n: u32, bytes: usize) {
    let blob = Blob(Shared::new("x".repeat(bytes)));
    let mut expected = None;
    for rows in [512, 64] {
        let kind = Kind::saved_owned::<Blob>(Blob::ID, "Blob", rows);
        let mut s = Store::new(rows, vec![(Blob::LIST, vec![kind])]);
        for _ in 0..n {
            s.spawn(blob.clone());
        }
        let mut scratch = Writer::new();
        let at = Location::caller();
        for cached in [true, false] {
            s.work().reset();
            let root = s.columns()[0].root(&mut scratch, cached, at);
            assert_eq!(*expected.get_or_insert(root), root);
            #[cfg(debug_assertions)]
            assert_eq!(
                s.work().counters().bytes_hashed(),
                u64::from(n) * (bytes as u64 + 4)
            );
        }
        s.work().reset();
        assert_eq!(
            s.columns()[0].root(&mut scratch, true, at),
            expected.unwrap()
        );
        #[cfg(debug_assertions)]
        assert_eq!(s.work().counters().bytes_hashed(), 0);
    }
}

pub fn exhausted_staging() {
    let mut s = Store::new(64, vec![]);
    s.spawn(());
    assert!(s.staging(u32::MAX).is_none());
    let mut next = vec![Entity {
        index: 9,
        generation: 2,
    }];
    let before = next.clone();
    assert!(!s.upcoming(u32::MAX, &mut next));
    assert_eq!(next, before);
    assert_eq!(s.len(), 1);
    #[cfg(target_pointer_width = "32")]
    {
        let empty = Store::new(64, vec![]);
        assert!(empty.staging(u32::MAX).is_none());
        let n = isize::MAX as u32 / std::mem::size_of::<Entity>() as u32;
        assert!(!empty.upcoming(n, &mut next));
        assert_eq!(next, before);
    }
}

#[derive(Clone, Copy)]
struct Value(u32);
impl Component for Value {
    const ID: u64 = 2;
    const LIST: ListId = ListId(2);
    const INDEX: u32 = 0;
    const CLASS: Class = Class::Derived;
    const LISTED: Listed = Listed::by_the_list_macro();
}
impl Stored for Value {}

pub fn loaded(rows: usize, generations: &[u32]) -> Store {
    let kinds = vec![Kind::derived::<Value>(Value::ID, "Value", rows)];
    let mut s = Store::new(rows, vec![(Value::LIST, kinds)]);
    let mut w = Writer::new();
    let n = generations.len() as u32;
    w.u32(n);
    // One generation run and one live run, each covering the allocator.
    for values in [true, false] {
        w.u32(1);
        w.u32(0);
        w.u32(n);
        if values {
            for generation in generations {
                w.u32(*generation);
            }
        }
    }
    let mut r = Reader::new(w.as_bytes());
    let capture = s.decode_allocator(&mut r).unwrap();
    r.finish().unwrap();
    s.restore(&capture);
    s
}

pub fn terminal_generation() {
    for rows in [64, 512] {
        let mut s = loaded(rows, &[u32::MAX]);
        let old = Entity {
            index: 0,
            generation: 0,
        };
        let last = s.at(0).unwrap();
        assert!(s.despawn(last));
        assert_eq!(s.len(), 0);
        let capture = s.capture();
        let mut saved = Writer::new();
        s.encode_allocator(&mut saved, Location::caller());
        let decoded = s
            .decode_allocator(&mut Reader::new(saved.as_bytes()))
            .unwrap();
        for mut opened in [Store::open(&capture), Store::open(&decoded)] {
            let next = opened.staging(1).unwrap();
            assert_ne!(next.entity(0).index, 0);
            let made = opened.commit(next)[0];
            assert_eq!(made.index, 1);
            assert!(!opened.alive(old));
            assert!(!opened.alive(last));
            assert!(!opened.despawn(old));
            assert!(opened.alive(made));
            opened.insert(made, Value(7));
            assert!(opened.get::<Value>(old).is_none());
            assert!(opened.get::<Value>(last).is_none());
            opened.for_each_with::<Value>(|_, writer, others| {
                assert_eq!(writer.0, 7);
                assert!(others.get(old).is_none());
                assert!(others.get(last).is_none());
            });
            assert_eq!(opened.len(), 1);
            opened.restore(&capture);
            assert_eq!(opened.spawn(()).index, 1);
        }
        assert_eq!(s.spawn(()).index, 1);
    }
}

#[cfg(debug_assertions)]
pub fn retirement_cost() {
    // One probe per dead candidate and one for the reusable slot, at most n+1.
    // Retirement adds no saved field: one four-byte generation per issued slot.
    for n in [8, 64] {
        let mut generations = vec![u32::MAX - 1; n];
        generations.push(0);
        let mut s = loaded(64, &generations);
        for index in 0..=n as u32 {
            assert!(s.despawn(s.at(index).unwrap()));
        }
        assert_eq!(s.len(), 0);
        let mut saved = Writer::new();
        s.encode_allocator(&mut saved, Location::caller());
        assert_eq!(saved.as_bytes().len(), 20 + 4 * (n + 1));
        s.work().reset();
        let made = s.spawn(());
        assert_eq!(made.index, n as u32);
        assert_eq!(s.work().counters().allocator_probes(), n as u64 + 1);
        // Refusing an oversized batch visits no slots and allocates no page.
        s.work().reset();
        assert!(s.staging(u32::MAX).is_none());
        let work = s.work().counters();
        assert_eq!(work.allocator_probes(), 0);
        assert_eq!(work.pages_allocated(), 0);
    }
}
