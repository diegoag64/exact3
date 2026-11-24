//! Content resources: named by digest in saves and hashes, absent from captures.

#[cfg(debug_assertions)]
#[path = "../../store/tests/alloc.rs"]
mod allocations;
use exact_game_core::data::{Reader, Shape};
#[cfg(debug_assertions)]
use exact_game_core::ContentFault;
use exact_game_core::{components, Data, Game, Identity, Registration, Settings, Sim, World};
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "content-test.Blob")]
struct Blob {
    #[data(owned)]
    bytes: Vec<u8>,
}

components! { resources: [Blob] }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
#[data(name = "content-test.Args")]
struct Args {
    bytes: u32,
}

struct Content<const BYTE: u8>;

impl<const BYTE: u8> Game for Content<BYTE> {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .computed::<Blob, Args>(|args| Blob {
                bytes: vec![BYTE; args.bytes as usize],
            })
    }

    fn setup(_: &mut World, _: &Args) {}

    fn tick(w: &mut World, _: &exact_game_core::Input, _: &Args) {
        assert_eq!(w.resource::<Blob>().bytes.first(), Some(&BYTE));
    }
}

struct Empty;

impl Game for Empty {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
    }

    fn setup(_: &mut World, _: &Args) {}

    fn tick(_: &mut World, _: &exact_game_core::Input, _: &Args) {}
}

struct Ordinary;

impl Game for Ordinary {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(Blob {
            bytes: vec![0x35; args.bytes as usize],
        });
    }

    fn tick(_: &mut World, _: &exact_game_core::Input, _: &Args) {}
}

struct NoContentSetup;

impl Game for NoContentSetup {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
    }

    fn setup(_: &mut World, args: &Args) {
        assert_eq!(args.bytes, 1, "checkpoint opening reran setup");
    }

    fn tick(_: &mut World, _: &exact_game_core::Input, _: &Args) {}
}

#[cfg(debug_assertions)]
struct Seeded<const BYTE: u8, const FAULT: u8>;

#[cfg(debug_assertions)]
impl<const BYTE: u8, const FAULT: u8> Game for Seeded<BYTE, FAULT> {
    type Args = Args;

    fn registration() -> Registration {
        let fault = match FAULT {
            1 => ContentFault::BytesInSave,
            2 => ContentFault::SkipDigest,
            3 => ContentFault::Rehash,
            4 => ContentFault::RebuildOnOpen,
            5 => ContentFault::CurrentArgsOnLoad,
            _ => panic!("unknown content seed"),
        };
        Registration::new()
            .list(list())
            .computed::<Blob, Args>(|args| Blob {
                bytes: vec![BYTE; args.bytes as usize],
            })
            .content_seeded(fault)
    }

    fn setup(_: &mut World, _: &Args) {}

    fn tick(_: &mut World, _: &exact_game_core::Input, _: &Args) {}
}

#[test]
fn checkpoints_forks_and_restores_share_the_sealed_content() {
    let mut sim = start::<Content<0x35>>(1);
    let parent_bytes = sim.world().resource::<Blob>().bytes.as_ptr();
    sim.set_args(Args { bytes: 2 });
    sim.step(1);
    let checkpoint = sim.checkpoint();
    let opened = checkpoint.open();
    assert_eq!(opened.world().resource::<Blob>().bytes.len(), 1);
    assert_eq!(
        opened.world().resource::<Blob>().bytes.as_ptr(),
        parent_bytes
    );
    let fork = sim
        .fork(exact_game_core::ForkBudget { ticks: 1, bytes: 0 })
        .unwrap();
    assert_eq!(fork.world().resource::<Blob>().bytes.as_ptr(), parent_bytes);
    sim.restore(&checkpoint).unwrap();
    assert_eq!(sim.world().resource::<Blob>().bytes.as_ptr(), parent_bytes);
}

#[cfg(debug_assertions)]
fn open_allocations(bytes: u32) -> u64 {
    let mut sim = start::<Content<0x35>>(bytes);
    let pointer = sim.world().resource::<Blob>().bytes.as_ptr();
    let checkpoint = sim.checkpoint();
    let before = allocations::allocations();
    let opened = checkpoint.open();
    let made = allocations::allocations() - before;
    assert_eq!(opened.world().resource::<Blob>().bytes.as_ptr(), pointer);
    made
}

#[cfg(debug_assertions)]
#[test]
fn checkpoint_open_work_is_independent_of_content_size() {
    let small = open_allocations(1 << 10);
    let large = open_allocations(1 << 20);
    println!("checkpoint open allocations at 1024 bytes: {small}; at 1048576 bytes: {large}");
    assert_eq!(small, large, "checkpoint open work grew with content size");
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "checkpoint content was rebuilt")]
fn seeded_open_that_rebuilds_content_is_refused() {
    let mut sim = start::<Seeded<0x35, 4>>(1);
    let parent_bytes = sim.world().resource::<Blob>().bytes.as_ptr();
    sim.set_args(Args { bytes: 2 });
    sim.step(1);
    let opened = sim.checkpoint().open();
    assert_eq!(
        opened.world().resource::<Blob>().bytes.len(),
        1,
        "checkpoint content was rebuilt"
    );
    assert_eq!(
        opened.world().resource::<Blob>().bytes.as_ptr(),
        parent_bytes,
        "checkpoint content was rebuilt"
    );
}

#[test]
fn a_save_rebuilds_content_from_the_arguments_that_sealed_it() {
    let mut sim = start::<Content<0x35>>(1);
    sim.set_args(Args { bytes: 2 });
    sim.step(1);
    let loaded = Sim::load::<Content<0x35>>(&sim.save()).expect("its own save loads");
    assert_eq!(loaded.world().resource::<Blob>().bytes.len(), 1);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the current arguments rebuilt content")]
fn seeded_load_that_uses_current_arguments_is_refused() {
    let mut sim = start::<Seeded<0x35, 5>>(1);
    sim.set_args(Args { bytes: 2 });
    sim.step(1);
    let loaded = Sim::load::<Seeded<0x35, 5>>(&sim.save())
        .unwrap_or_else(|error| panic!("the current arguments rebuilt content: {error}"));
    assert_eq!(
        loaded.world().resource::<Blob>().bytes.len(),
        1,
        "the current arguments rebuilt content"
    );
}

#[test]
fn a_resource_changed_between_content_and_saved_is_refused_both_ways() {
    let content = start::<Content<0x35>>(8).save();
    let error = match Sim::load::<Ordinary>(&content) {
        Ok(_) => panic!("content loaded as an ordinary resource"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains("content-test.Blob"), "{error}");
    assert!(
        error.contains("content") && error.contains("ordinary resource"),
        "{error}"
    );
    assert!(
        error.contains("register it as content") && error.contains("migrate the save"),
        "{error}"
    );

    let ordinary = start::<Ordinary>(8).save();
    let error = match Sim::load::<Content<0x35>>(&ordinary) {
        Ok(_) => panic!("ordinary resource loaded as content"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains("content-test.Blob"), "{error}");
    assert!(
        error.contains("ordinary resource") && error.contains("content"),
        "{error}"
    );
    assert!(
        error.contains("register it as content") && error.contains("migrate the save"),
        "{error}"
    );
}

#[test]
fn a_game_without_content_runs_no_setup_when_a_checkpoint_opens() {
    let mut sim = start::<NoContentSetup>(1);
    sim.set_args(Args { bytes: 2 });
    sim.step(1);
    let opened = sim.checkpoint().open();
    assert_eq!(opened.tick(), exact_game_core::Tick(1));
}

struct SaveLayout {
    resource_count: usize,
    resource_entry: std::ops::Range<usize>,
    resource_value: usize,
}

fn save_layout(bytes: &[u8]) -> SaveLayout {
    let r = &mut Reader::new(bytes);
    r.take(8).unwrap();
    r.u32().unwrap();
    Identity::decode(r).unwrap();
    r.u32().unwrap();
    r.u64().unwrap();
    Shape::decode(r).unwrap();
    let columns = r.count().unwrap();
    for _ in 0..columns {
        r.u64().unwrap();
        assert_eq!(r.u8().unwrap(), 0);
        Shape::decode(r).unwrap();
    }
    let resource_count = r.position();
    let resources = r.count().unwrap();
    assert_eq!(resources, 1);
    let start = r.position();
    r.u64().unwrap();
    let storage = r.u8().unwrap();
    if storage == 0 {
        Shape::decode(r).unwrap();
    } else {
        assert_eq!(storage, 1);
        r.u64().unwrap();
    }
    let resource_entry = start..r.position();
    r.u64().unwrap();
    r.u64().unwrap();
    r.bytes().unwrap();
    if storage == 1 {
        r.bytes().unwrap();
    }
    r.bytes().unwrap();
    for _ in 0..columns {
        r.bytes().unwrap();
    }
    SaveLayout {
        resource_count,
        resource_entry,
        resource_value: r.position(),
    }
}

#[test]
fn a_duplicate_content_id_is_refused_in_the_header() {
    let mut save = start::<Content<0x35>>(8).save();
    let layout = save_layout(&save);
    let entry = save[layout.resource_entry.clone()].to_vec();
    save[layout.resource_count..layout.resource_count + 4].copy_from_slice(&2u32.to_le_bytes());
    save.splice(layout.resource_entry.end..layout.resource_entry.end, entry);
    let error = Sim::load::<Content<0x35>>(&save).unwrap_err_or_string();
    assert!(
        error.contains("content-test.Blob") || error.contains("0x"),
        "{error}"
    );
    assert!(
        error.contains("twice") || error.contains("duplicate"),
        "{error}"
    );
}

#[test]
fn a_nonempty_content_section_is_refused_in_the_header() {
    let mut save = start::<Content<0x35>>(8).save();
    let layout = save_layout(&save);
    save[layout.resource_value..layout.resource_value + 4].copy_from_slice(&1u32.to_le_bytes());
    save.insert(layout.resource_value + 4, 0x35);
    let error = Sim::load::<Content<0x35>>(&save).unwrap_err_or_string();
    assert!(
        error.contains("content") && error.contains("section"),
        "{error}"
    );
    assert!(error.contains("empty"), "{error}");
}

#[test]
fn a_count_larger_than_the_header_can_hold_is_refused_by_its_bound() {
    let mut save = start::<Content<0x35>>(8).save();
    let layout = save_layout(&save);
    save[layout.resource_count..layout.resource_count + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let error = Sim::load::<Content<0x35>>(&save).unwrap_err_or_string();
    assert!(
        error.contains("count") && error.contains("bytes"),
        "{error}"
    );
}

#[test]
fn ten_thousand_seeded_header_mutations_load_the_same_world_or_refuse() {
    let save = start::<Content<0x35>>(8).save();
    let header_len = save_layout(&save).resource_entry.end;
    let expected = Sim::load::<Content<0x35>>(&save).unwrap().hash();
    let mut state = 0x243f_6a88u32;
    #[cfg(debug_assertions)]
    let mut most_allocations = 0;
    for case in 0..10_000 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut changed = save.clone();
        let at = state as usize % header_len;
        let bit = 1 << ((state >> 27) & 7);
        changed[at] ^= bit as u8;
        #[cfg(debug_assertions)]
        let before = allocations::allocations();
        let loaded = catch_unwind(AssertUnwindSafe(|| Sim::load::<Content<0x35>>(&changed)))
            .unwrap_or_else(|_| panic!("header mutation {case} panicked at byte {at}"));
        #[cfg(debug_assertions)]
        {
            let made = allocations::allocations() - before;
            most_allocations = most_allocations.max(made);
            assert!(
                made <= 128,
                "header mutation {case} allocated {made} times, past the fixed bound of 128"
            );
        }
        if let Ok(sim) = loaded {
            assert_eq!(
                sim.hash(),
                expected,
                "header mutation {case} changed the world"
            );
        }
    }
    #[cfg(debug_assertions)]
    println!("most allocations made by one header mutation: {most_allocations}");
}

trait LoadText {
    fn unwrap_err_or_string(self) -> String;
}

impl LoadText for Result<Sim, exact_game_core::LoadError> {
    fn unwrap_err_or_string(self) -> String {
        match self {
            Ok(_) => panic!("crafted save loaded"),
            Err(error) => error.to_string(),
        }
    }
}

fn start<G: Game<Args = Args>>(bytes: u32) -> Sim {
    Sim::new::<G>(Args { bytes }, 7, Identity::default()).unwrap()
}

fn save_size<G: Game<Args = Args>>(bytes: u32) -> usize {
    start::<G>(bytes).save().len()
}

#[test]
fn a_megabyte_of_content_adds_less_than_one_kibibyte_to_a_save() {
    let empty = save_size::<Empty>(0);
    let content = save_size::<Content<0x35>>(1 << 20);
    println!("empty save {empty} bytes; content save {content} bytes");
    assert!(
        content < empty + 1024,
        "content added {} bytes to a save, not fewer than 1024",
        content.saturating_sub(empty)
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "content added")]
fn seeded_content_bytes_in_a_save_are_refused() {
    let empty = save_size::<Empty>(0);
    let content = save_size::<Seeded<0x35, 1>>(1 << 20);
    assert!(
        content < empty + 1024,
        "content added {} bytes to a save, not fewer than 1024",
        content.saturating_sub(empty)
    );
}

#[test]
fn a_load_names_changed_content_and_both_digests() {
    let save = start::<Content<0x35>>(4096).save();
    let error = match Sim::load::<Content<0x53>>(&save) {
        Ok(_) => panic!("changed content loaded"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains("content-test.Blob"), "{error}");
    assert!(error.matches("0x").count() >= 2, "{error}");
    assert!(
        error.contains("use the content that wrote the save"),
        "{error}"
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a changed content digest was accepted")]
fn seeded_load_that_skips_the_digest_is_refused() {
    let save = start::<Content<0x35>>(4096).save();
    assert!(
        Sim::load::<Seeded<0x53, 2>>(&save).is_err(),
        "a changed content digest was accepted"
    );
}

#[test]
fn two_runs_with_content_agree_tick_by_tick() {
    let (mut a, mut b) = (start::<Content<0x35>>(4096), start::<Content<0x35>>(4096));
    for tick in 0..120 {
        assert_eq!(a.hash(), b.hash(), "before tick {tick}");
        a.advance(1, &Settings::default());
        b.advance(1, &Settings::default());
    }
}

#[test]
fn content_is_set_once_and_is_immutable() {
    let mut sim = start::<Content<0x35>>(16);
    let insert = catch_unwind(AssertUnwindSafe(|| {
        sim.edit(|w| w.insert_resource(Blob { bytes: vec![1] }))
    }))
    .expect_err("a second content value was admitted");
    let insert = insert.downcast_ref::<String>().unwrap();
    assert!(insert.contains("content-test.Blob"), "{insert}");
    assert!(
        insert.contains("initialised by `computed` or `supplied`"),
        "{insert}"
    );

    let mut sim = start::<Content<0x35>>(16);
    let write = catch_unwind(AssertUnwindSafe(|| {
        sim.edit(|w| w.resource_mut::<Blob>().bytes[0] = 1)
    }))
    .expect_err("content was written");
    let write = write.downcast_ref::<String>().unwrap();
    assert!(write.contains("content-test.Blob"), "{write}");
    assert!(
        write.contains("content resource `content-test.Blob` is immutable"),
        "{write}"
    );
}

#[cfg(debug_assertions)]
fn hash_work<G: Game<Args = Args>>(bytes: u32) -> u64 {
    let mut sim = start::<G>(bytes);
    sim.reset_counters();
    for _ in 0..2 {
        sim.advance(1, &Settings::default());
        let _ = sim.hash();
    }
    sim.counters().bytes_hashed()
}

#[cfg(debug_assertions)]
fn content_hash_work_is_bounded<G: Game<Args = Args>>() {
    let (small, large) = (hash_work::<G>(1 << 10), hash_work::<G>(1 << 20));
    println!("hash work at 1024 bytes: {small}; at 1048576 bytes: {large}");
    assert!(
        large <= small + 256,
        "hashing 1024 bytes counted {small} bytes, while hashing 1048576 counted {large}; \
         content size added more than the 256-byte fixed bound"
    );
}

#[cfg(debug_assertions)]
#[test]
fn a_ticks_hash_work_does_not_grow_with_content_size() {
    content_hash_work_is_bounded::<Content<0x35>>();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "content size added more than")]
fn seeded_rehash_of_content_is_refused() {
    content_hash_work_is_bounded::<Seeded<0x35, 3>>();
}
