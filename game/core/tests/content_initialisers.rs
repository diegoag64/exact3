use exact_game_core::data::{
    encode,
    refusal::{Argument, Fragment},
    shown, Named,
};
use exact_game_core::*;

#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "content-lifecycle.Blob")]
struct Blob(#[data(owned)] Vec<u8>);
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Seen(u8);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picture(u8);
components! { resources: [Blob, Seen], looks: [Picture] }

fn resolve(value: Blob, registration: &Registration) -> Result<Blob, Fragment> {
    assert!(registration.lists().iter().any(|l| l.id == list().id));
    assert_eq!(registration.tick_rate(), 60);
    assert_eq!(registration.supplied_ids().collect::<Vec<_>>(), [Blob::ID]);
    Ok(value)
}
struct Supplied<const FAULT: u8 = 0>;
impl<const FAULT: u8> Game for Supplied<FAULT> {
    type Args = ();
    fn registration() -> Registration {
        let registration = Registration::new().list(list()).supplied::<Blob>(resolve);
        #[cfg(debug_assertions)]
        let registration = match FAULT {
            1 => registration.content_seeded(ContentFault::SkipRestore),
            2 => registration.content_seeded(ContentFault::DecodeOnAdmit),
            3 => registration.content_seeded(ContentFault::ResolveOnRestore),
            4 => registration.content_seeded(ContentFault::RebuildOnOpen),
            5 => registration.content_seeded(ContentFault::UnlimitedSource),
            _ => registration,
        };
        registration
    }
    fn setup(w: &mut World, _: &()) {
        assert_eq!(
            w.resource::<Blob>().0[0],
            17,
            "setup requires the starting row"
        );
        w.insert_resource(Seen(17));
        w.spawn(Transform(math::Pose::IDENTITY));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let value = w.resource::<Blob>().0[0];
        w.resource_mut::<Seen>().0 = value;
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Transform>(w, |_, _, out| {
            out.look(Picture(w.resource::<Blob>().0[0]));
        });
    }
}
fn source(n: usize) -> (Content, u64, u64) {
    let source = Content::default();
    let a = source.add(encode(&Blob(vec![17; n])));
    let b = source.add(encode(&Blob(vec![29; n])));
    (source, a, b)
}
fn start<const F: u8>(source: &Content, digest: u64) -> Sim {
    Sim::new_with::<Supplied<F>>((), 7, Identity::default(), source, &[(Blob::ID, digest)]).unwrap()
}
fn edit(sim: &mut Sim, id: u64, digest: u64, tick: u64) -> Result<(), Refused> {
    sim.input(InputEvent {
        at: Tick(tick),
        player: Player(0),
        kind: InputKind::Content {
            resource: id,
            digest,
        },
    })
}
fn value(sim: &Sim) -> u8 {
    sim.world().resource::<Blob>().0[0]
}
macro_rules! refused {
    ($result:expr, $variant:path) => {
        match $result {
            Err(error) => {
                let text = error.to_string();
                let $variant(fragment) = error else {
                    panic!("expected a content refusal, got {text}");
                };
                (fragment, text)
            }
            Ok(_) => panic!("a refused operation succeeded"),
        }
    };
}

fn check_refusal(
    (fragment, text): (Fragment, String),
    code: &str,
    id: u64,
    name: &'static str,
    digests: &[u64],
    words: &[&str],
) {
    let mut arguments = vec![Argument::Unsigned(id), Argument::Text(name)];
    arguments.extend(digests.iter().copied().map(Argument::Unsigned));
    assert_eq!(fragment.data.code, code);
    assert_eq!(fragment.data.arguments, arguments);
    if cfg!(all(target_arch = "wasm32", not(debug_assertions))) {
        assert_eq!(text, code);
    } else {
        for word in words {
            assert!(text.contains(word), "{text}");
        }
    }
}

#[test]
fn supplied_start_load_and_early_refusals() {
    let (source, a, _) = source(8192);
    let sim = start::<0>(&source.clone(), a);
    let save = sim.save();
    assert_eq!(Sim::inspect(&save).unwrap().content, [(Blob::ID, a)]);
    assert!(!save.windows(32).any(|b| b == [17; 32]));
    assert_eq!(
        Sim::load_with::<Supplied>(&save, &source).unwrap().hash(),
        sim.hash()
    );
    let name = shown(Blob::NAME);
    check_refusal(
        refused!(
            Sim::new::<Supplied>((), 7, Identity::default()),
            SimError::InitialContent
        ),
        "E0490",
        Blob::ID,
        name,
        &[],
        &["new_with"],
    );
    check_refusal(
        refused!(Sim::load::<Supplied>(&save), LoadError::Content),
        "E0490",
        Blob::ID,
        name,
        &[],
        &["load_with"],
    );
    check_refusal(
        refused!(
            Sim::load_with::<Supplied>(&save, &Content::default()),
            LoadError::Content
        ),
        "E0492",
        Blob::ID,
        name,
        &[a],
        &[Blob::NAME, "supply the content"],
    );
    #[cfg(debug_assertions)]
    {
        for (bytes, sentence) in [
            (vec![0xff], "decode"),
            (encode(&Blob(vec![19; 8192])), "canonical"),
        ] {
            let bad = Content::default();
            bad.add_seeded(a, bytes);
            let (_, error) = refused!(Sim::load_with::<Supplied>(&save, &bad), LoadError::Content);
            assert!(
                error.contains("content-lifecycle.Blob") && error.contains(sentence),
                "{error}"
            );
        }
    }
}

#[test]
fn edits_admit_at_their_tick_and_invalidate_read_tracked_presentation() {
    let (source, a, b) = source(1024);
    let mut sim = start::<0>(&source, a);
    sim.present(&Settings::default());
    edit(&mut sim, Blob::ID, b, 5).unwrap();
    for _ in 0..5 {
        sim.step(1);
        assert_eq!(value(&sim), 17);
    }
    sim.present(&Settings::default());
    sim.step(1);
    assert_eq!(value(&sim), 29);
    assert_eq!(sim.world().resource::<Seen>().0, 29);
    let report = sim.present(&Settings::default());
    assert!(report.scopes_rerun > 0);
    assert_eq!(Sim::inspect(&sim.save()).unwrap().content, [(Blob::ID, b)]);
    let bad = source.add(vec![0xff]);
    for (id, name, digest, code, args, text) in [
        (Blob::ID, shown(Blob::NAME), 1, "E0492", &[1][..], "supply"),
        (
            Blob::ID,
            shown(Blob::NAME),
            bad,
            "E0493",
            &[bad][..],
            "decode",
        ),
        (Seen::ID, shown(Seen::NAME), b, "E0496", &[], "not content"),
        (0, "unknown", b, "E0496", &[], "not content"),
    ] {
        let before = (sim.hash(), sim.save());
        check_refusal(
            refused!(edit(&mut sim, id, digest, 7), Refused::Content),
            code,
            id,
            name,
            args,
            &[text],
        );
        assert_eq!((sim.hash(), sim.save()), before);
    }
}
fn same_continuation(a: &Sim, b: &Sim) {
    assert_eq!(a.hash(), b.hash(), "continuation world hash differs");
    assert_eq!(a.save(), b.save(), "saved state or pending inputs differ");
}
fn restore_case<const F: u8>() {
    let (source, a, b) = source(1024);
    let mut sim = start::<F>(&source, a);
    sim.hold_confirmation();
    let before = sim.checkpoint();
    edit(&mut sim, Blob::ID, b, 0).unwrap();
    let pending = sim.checkpoint();
    let mut uninterrupted = pending.open();
    sim.step(1);
    uninterrupted.step(1);
    same_continuation(&sim, &uninterrupted);
    assert_eq!(value(&sim), 29);
    sim.restore(&before).unwrap();
    assert_eq!(value(&sim), 17, "restore skipped captured content");
    assert_eq!(Sim::inspect(&sim.save()).unwrap().content, [(Blob::ID, a)]);
    edit(&mut sim, Blob::ID, b, 0).unwrap();
    sim.step(1);
    assert_eq!(value(&sim), 29);
    sim.restore(&pending).unwrap();
    assert_eq!(value(&sim), 17);
    sim.step(1);
    assert_eq!(value(&sim), 29);
    let mut fork = pending.open();
    fork.step(1);
    assert_eq!(value(&fork), 29);
    for _ in 0..8 {
        same_continuation(&sim, &uninterrupted);
        same_continuation(&fork, &uninterrupted);
        sim.step(1);
        fork.step(1);
        uninterrupted.step(1);
    }
}
#[test]
fn restore_and_open_preserve_both_content_and_pending_edits() {
    restore_case::<0>();
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "restore skipped captured content")]
fn seeded_skip_restore_is_refused() {
    restore_case::<1>();
}

fn load_case<const F: u8>() {
    let (source, a, b) = source(8192);
    let mut sim = start::<F>(&source, a);
    edit(&mut sim, Blob::ID, b, 5).unwrap();
    let save = sim.save();
    let only_a = Content::default();
    assert_eq!(only_a.add(encode(&Blob(vec![17; 8192]))), a);
    check_refusal(
        refused!(
            Sim::load_with::<Supplied<F>>(&save, &only_a),
            LoadError::Content
        ),
        "E0492",
        Blob::ID,
        shown(Blob::NAME),
        &[b],
        &["supply"],
    );
    let mut loaded = Sim::load_with::<Supplied<F>>(&save, &source).unwrap();
    for _ in 0..8 {
        same_continuation(&sim, &loaded);
        sim.step(1);
        loaded.step(1);
    }
    assert_eq!(value(&loaded), 29);
    let mut admitted = Sim::load_with::<Supplied<F>>(&loaded.save(), &source).unwrap();
    for _ in 0..8 {
        same_continuation(&sim, &loaded);
        same_continuation(&sim, &admitted);
        sim.step(1);
        loaded.step(1);
        admitted.step(1);
    }
    assert_eq!(value(&loaded.checkpoint().open()), 29);
    assert_eq!(value(&start::<0>(&source, a)), 17);
    #[cfg(debug_assertions)]
    assert_eq!(loaded.content_work().setups, 0, "load ran setup");
}
#[test]
fn pending_edits_load_and_edited_content_never_runs_setup() {
    load_case::<0>();
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "continuation world hash differs")]
fn seeded_scratch_setup_is_refused() {
    load_case::<4>();
}

#[cfg(debug_assertions)]
fn work_case<const F: u8>() {
    for n in [1024, 8192] {
        let (source, a, b) = source(n);
        let mut sim = start::<F>(&source, a);
        sim.hold_confirmation();
        let before = sim.checkpoint();
        edit(&mut sim, Blob::ID, b, 0).unwrap();
        let queued = sim.content_work();
        assert_eq!(queued.decoded, 2 * (n as u64 + 4));
        assert_eq!(queued.hashed, queued.decoded);
        assert_eq!(queued.encoded, queued.decoded);
        sim.step(1);
        assert_eq!(sim.content_work(), queued, "admission did content work");
        sim.restore(&before).unwrap();
        assert_eq!(sim.content_work(), queued, "restore resolved content");
        println!("content {n}: admission and restore decode/hash/resolve = 0");
    }
}
#[cfg(debug_assertions)]
#[test]
fn admission_and_restore_touch_no_content_bytes_at_eightfold_sizes() {
    work_case::<0>();
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "admission did content work")]
fn seeded_admission_decode_is_refused() {
    work_case::<2>();
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "restore resolved content")]
fn seeded_restore_resolve_is_refused() {
    work_case::<3>();
}

struct Computed<const BAD: bool = false>;
impl<const BAD: bool> Game for Computed<BAD> {
    type Args = u32;
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .computed::<Blob, u32>(|n| Blob(vec![17; *n as usize]));
        #[cfg(debug_assertions)]
        let registration = if BAD {
            registration.content_seeded(ContentFault::AdmitComputed)
        } else {
            registration
        };
        registration
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
#[test]
fn computed_makers_use_sealed_arguments_and_load_and_open_skip_setup() {
    let mut sim = Sim::new::<Computed>(1024, 7, Identity::default()).unwrap();
    sim.set_args(8192u32);
    sim.step(1);
    let loaded = Sim::load::<Computed>(&sim.save()).unwrap();
    assert_eq!(loaded.world().resource::<Blob>().0.len(), 1024);
    #[cfg(debug_assertions)]
    {
        assert_eq!(
            (loaded.content_work().setups, loaded.content_work().makers),
            (0, 1)
        );
        let open = sim.checkpoint().open();
        assert_eq!(
            (open.content_work().setups, open.content_work().makers),
            (0, 0)
        );
    }
    let before = sim.save();
    check_refusal(
        refused!(edit(&mut sim, Blob::ID, 0, 1), Refused::Content),
        "E0495",
        Blob::ID,
        shown(Blob::NAME),
        &[],
        &["computed from the arguments"],
    );
    assert_eq!(sim.save(), before);
}
struct WrongArgs;
impl Game for WrongArgs {
    type Args = ();
    fn registration() -> Registration {
        Computed::<false>::registration()
    }
    fn setup(_: &mut World, _: &()) {
        panic!("wrong maker reached setup");
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
#[test]
fn a_maker_of_another_argument_type_is_refused_before_setup() {
    check_refusal(
        refused!(
            Sim::new::<WrongArgs>((), 0, Identity::default()),
            SimError::InitialContent
        ),
        "E0497",
        Blob::ID,
        shown(Blob::NAME),
        &[],
        &["Args", Blob::NAME],
    );
}

#[cfg(debug_assertions)]
fn computed_edit<const BAD: bool>() -> bool {
    let (source, _, b) = source(1024);
    let mut sim =
        Sim::new_with::<Computed<BAD>>(1024, 7, Identity::default(), &source, &[]).unwrap();
    let result = edit(&mut sim, Blob::ID, b, 0);
    if result.is_ok() {
        sim.step(1);
        assert!(matches!(
            Sim::load_with::<Computed<BAD>>(&sim.save(), &source),
            Err(LoadError::ContentMismatch { .. })
        ));
    }
    result.is_err_and(|e| e.to_string().contains("computed from the arguments"))
}
#[cfg(debug_assertions)]
#[test]
fn a_computed_edit_is_refused_and_admitting_it_breaks_the_next_load() {
    assert!(computed_edit::<false>());
    assert!(!computed_edit::<true>());
}

mod noncanonical {
    use super::*;
    #[derive(Clone, Copy)]
    struct Normal(u8);
    impl data::Named for Normal {
        const NAME: &'static str = "content-lifecycle.Normal";
    }
    impl data::Data for Normal {
        fn encode(&self, w: &mut data::Writer) {
            w.u8(self.0 & 1);
        }
        fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
            Ok(Self(r.u8()? & 1))
        }
        fn shape() -> data::Shape {
            data::Shape::U8
        }
    }
    components! { resources: [Normal] }
    struct Test;
    impl Game for Test {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .supplied::<Normal>(|n, _| Ok(n))
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    #[test]
    fn decodable_but_noncanonical_source_bytes_are_refused() {
        let source = Content::default();
        let digest = source.add(vec![3]);
        let error = refused!(
            Sim::new_with::<Test>((), 0, Identity::default(), &source, &[(Normal::ID, digest)]),
            SimError::InitialContent
        );
        let canonical = source.add(encode(&Normal(1)));
        check_refusal(
            error,
            "E0494",
            Normal::ID,
            shown(Normal::NAME),
            &[digest, canonical],
            &[Normal::NAME, "canonical"],
        );
    }
}

struct Resolver<const MODE: u8>;
impl<const MODE: u8> Game for Resolver<MODE> {
    type Args = ();
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .supplied::<Blob>(|mut value, _| {
                if value.0[0] == 29 {
                    if MODE == 1 || MODE == 3 {
                        value.0[0] = 31;
                    } else if MODE == 2 {
                        let mut hash = data::Hasher::new();
                        hash.bytes(&encode(&value));
                        let arguments =
                            vec![Blob::ID.into(), Blob::NAME.into(), hash.finish().into()];
                        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
                        return Err(Fragment::delivery("E0493", arguments));
                        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                        return Err(Fragment::new(
                            "content-lifecycle.Blob: restore the required row".into(),
                            "E0493",
                            arguments,
                        ));
                    }
                }
                Ok(value)
            });
        #[cfg(debug_assertions)]
        let registration = if MODE == 3 {
            registration.content_seeded(ContentFault::TrustResolver)
        } else {
            registration
        };
        registration
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn resolver_refusal<const MODE: u8>() {
    let (source, a, b) = source(1024);
    let good = Sim::new_with::<Resolver<0>>((), 0, Identity::default(), &source, &[(Blob::ID, b)])
        .unwrap();
    let check = |error| {
        if MODE == 2 {
            check_refusal(error, "E0493", Blob::ID, Blob::NAME, &[b], &[Blob::NAME]);
        } else {
            let mut changed = Blob(vec![29; 1024]);
            changed.0[0] = 31;
            let actual = source.add(encode(&changed));
            check_refusal(
                error,
                "E0494",
                Blob::ID,
                shown(Blob::NAME),
                &[b, actual],
                &[Blob::NAME, &format!("{b:#018x}")],
            );
        }
    };
    check(refused!(
        Sim::new_with::<Resolver<MODE>>((), 0, Identity::default(), &source, &[(Blob::ID, b)]),
        SimError::InitialContent
    ));
    check(refused!(
        Sim::load_with::<Resolver<MODE>>(&good.save(), &source),
        LoadError::Content
    ));
    let mut sim =
        Sim::new_with::<Resolver<MODE>>((), 0, Identity::default(), &source, &[(Blob::ID, a)])
            .unwrap();
    let before = (sim.hash(), sim.save());
    check(refused!(edit(&mut sim, Blob::ID, b, 5), Refused::Content));
    assert_eq!(
        (sim.hash(), sim.save()),
        before,
        "a refused resolver wrote state"
    );
}
#[test]
fn a_resolver_that_changes_encoded_content_is_refused_at_every_entry() {
    resolver_refusal::<1>();
}
#[test]
fn a_resolver_refuses_by_name_before_writing_at_every_entry() {
    resolver_refusal::<2>();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a refused operation succeeded")]
fn seeded_trusting_a_resolvers_encoding_is_refused() {
    resolver_refusal::<3>();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "continuation world hash differs")]
fn seeded_continuation_with_an_unchecked_resource_is_refused() {
    let (source, a, _) = source(1024);
    let sim = start::<0>(&source, a);
    let mut loaded = Sim::load_with::<Supplied>(&sim.save(), &source).unwrap();
    loaded.edit(|w| w.resource_mut::<Seen>().0 = 19);
    same_continuation(&sim, &loaded);
}

#[test]
fn resolver_registration_exposes_rate_and_supplied_ids_only() {
    let registration = Registration::new()
        .list(list())
        .hz(120)
        .computed::<Seen, ()>(|_| Seen(0))
        .supplied::<Blob>(|b, r| {
            assert_eq!(r.tick_rate(), 120);
            assert_eq!(r.supplied_ids().collect::<Vec<_>>(), [Blob::ID]);
            Ok(b)
        });
    assert_eq!(registration.tick_rate(), 120);
    assert_eq!(registration.supplied_ids().collect::<Vec<_>>(), [Blob::ID]);
}

#[cfg(debug_assertions)]
fn no_world_on_refusal<const SEED: bool>() {
    struct Refusing<const SEED: bool>;
    impl<const SEED: bool> Game for Refusing<SEED> {
        type Args = ();
        fn registration() -> Registration {
            let r = Resolver::<2>::registration();
            if SEED {
                r.content_seeded(ContentFault::BuildBeforeResolve)
            } else {
                r
            }
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let (source, _, b) = source(1024);
    let good = Sim::new_with::<Resolver<0>>((), 0, Identity::default(), &source, &[(Blob::ID, b)])
        .unwrap();
    let count = source.world_constructions();
    assert_eq!(count, 1);
    assert!(
        Sim::new_with::<Refusing<SEED>>((), 0, Identity::default(), &source, &[(Blob::ID, b)])
            .is_err()
    );
    assert_eq!(
        source.world_constructions(),
        count,
        "a refused start built a world"
    );
    assert!(Sim::load_with::<Refusing<SEED>>(&good.save(), &source).is_err());
    assert_eq!(
        source.world_constructions(),
        count,
        "a refused load built a world"
    );
    for bad in [
        Content::default(),
        {
            let c = Content::default();
            c.add_seeded(b, vec![0xff]);
            c
        },
        {
            let c = Content::default();
            c.add_seeded(b, data::encode(&Blob(vec![31])));
            c
        },
    ] {
        assert!(Sim::load_with::<Resolver<0>>(&good.save(), &bad).is_err());
        assert_eq!(bad.world_constructions(), 0, "a refused load built a world");
        assert!(
            Sim::new_with::<Resolver<0>>((), 0, Identity::default(), &bad, &[(Blob::ID, b)])
                .is_err()
        );
        assert_eq!(
            bad.world_constructions(),
            0,
            "a refused start built a world"
        );
    }
}
#[cfg(debug_assertions)]
#[test]
fn refused_starts_and_loads_construct_no_world() {
    no_world_on_refusal::<false>();
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a refused start built a world")]
fn seeded_world_before_resolution_is_refused() {
    no_world_on_refusal::<true>();
}

#[cfg(debug_assertions)]
#[test]
fn metadata_checks_refuse_wrong_rate_and_computed_ids() {
    fn accepts(rate: u32, ids: impl Iterator<Item = u64>) -> bool {
        rate == 120 && ids.collect::<Vec<_>>() == [Blob::ID]
    }
    let r = Registration::new()
        .list(list())
        .hz(120)
        .computed::<Seen, ()>(|_| Seen(0))
        .supplied::<Blob>(resolve);
    assert!(accepts(r.tick_rate(), r.supplied_ids()));
    assert!(!accepts(60, r.supplied_ids()));
    assert!(!accepts(r.tick_rate(), r.supplied_ids().chain([Seen::ID])));
}

#[cfg(debug_assertions)]
fn shared_pending(n: u64, seed: bool) -> bool {
    let (mut source, a, b) = source(1024);
    let mut sim = start::<0>(&source, a);
    for tick in 1..=n {
        edit(&mut sim, Blob::ID, b, tick).unwrap();
    }
    let save = sim.save();
    if seed {
        source.seed_duplicate_resolutions();
    }
    let mut accepts = true;
    for loaded in [
        Sim::load_with::<Supplied<0>>(&save, &source).unwrap(),
        Sim::load_reported_with::<Supplied<0>>(&save, Some(&source))
            .unwrap()
            .0,
    ] {
        let count = loaded.content_work().resolutions;
        eprintln!("content events {n}: {count} resolutions including one starting digest");
        accepts &= count == 2;
        assert_eq!(loaded.hash(), sim.hash());
    }
    accepts
}
#[test]
#[cfg(debug_assertions)]
fn repeated_pending_content_is_resolved_once_per_digest() {
    for n in [16, 4096] {
        assert!(shared_pending(n, false));
    }
}
#[test]
#[cfg(debug_assertions)]
fn seeded_repeated_decodes_exceed_the_content_bound() {
    for n in [16, 4096] {
        assert!(!shared_pending(n, true));
    }
}
#[test]
fn accepted_content_above_the_old_load_budget_loads() {
    let (source, a, b) = source(33 << 20);
    let mut sim = start::<0>(&source, a);
    edit(&mut sim, Blob::ID, b, 1).unwrap();
    for loaded in [
        Sim::load_with::<Supplied<0>>(&sim.save(), &source).unwrap(),
        Sim::load_reported_with::<Supplied<0>>(&sim.save(), Some(&source))
            .unwrap()
            .0,
    ] {
        assert_eq!(loaded.save(), sim.save());
    }
}

fn ceiling<const F: u8>() {
    let source = Content::default();
    let a = source.add(encode(&Blob(vec![17; data::CONTENT_BYTES - 4])));
    let b = source.add(encode(&Blob(vec![29])));
    let mut sim = start::<F>(&source, a);
    let before = sim.save();
    let hash = sim.hash();
    let result = edit(&mut sim, Blob::ID, b, 1);
    if result.is_ok() {
        assert!(Sim::load_with::<Supplied<0>>(&sim.save(), &source).is_err());
        assert!(Sim::load_reported_with::<Supplied<0>>(&sim.save(), Some(&source)).is_err());
    }
    assert!(
        matches!(result, Err(Refused::Content(e)) if e.data.code == "E0121"),
        "an admitted edit crosses the content ceiling"
    );
    assert_eq!(sim.hash(), hash);
    assert_eq!(sim.save(), before);
    edit(&mut sim, Blob::ID, a, 1).unwrap();
    for loaded in [
        Sim::load_with::<Supplied<0>>(&sim.save(), &source).unwrap(),
        Sim::load_reported_with::<Supplied<0>>(&sim.save(), Some(&source))
            .unwrap()
            .0,
    ] {
        assert_eq!(loaded.save(), sim.save());
    }
}

#[test]
fn content_at_the_ceiling_refuses_an_edit_without_changing_the_save() {
    ceiling::<0>();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "an admitted edit crosses the content ceiling")]
fn seeded_unbounded_content_door_is_refused() {
    ceiling::<5>();
}

mod shared_digest {
    use super::*;
    #[derive(Clone, Data)]
    struct Twin(#[data(owned)] Vec<u8>);
    components! { resources: [Twin] }
    struct Build;
    impl Game for Build {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(super::list())
                .list(list())
                .supplied::<Blob>(|v, _| Ok(v))
                .supplied::<Twin>(|v, _| Ok(v))
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    #[test]
    fn several_resources_count_the_same_source_bytes_once() {
        let source = Content::default();
        let digest = source.add(encode(&Blob(vec![17; 129 << 20])));
        let mut sim = Sim::new_with::<Build>(
            (),
            0,
            Identity::default(),
            &source,
            &[(Blob::ID, digest), (Twin::ID, digest)],
        )
        .unwrap();
        for id in [Blob::ID, Twin::ID] {
            edit(&mut sim, id, digest, 1).unwrap();
        }
        let pending = source.add(encode(&Blob(vec![
            29;
            data::CONTENT_BYTES - (129 << 20) - 8
        ])));
        for id in [Blob::ID, Twin::ID] {
            edit(&mut sim, id, pending, 2).unwrap();
        }
        let before = sim.save();
        let extra = source.add(encode(&Blob(vec![31])));
        assert!(
            matches!(edit(&mut sim, Blob::ID, extra, 3), Err(Refused::Content(e)) if e.data.code == "E0121")
        );
        assert_eq!(sim.save(), before);
        for loaded in [
            Sim::load_with::<Build>(&sim.save(), &source).unwrap(),
            Sim::load_reported_with::<Build>(&sim.save(), Some(&source))
                .unwrap()
                .0,
        ] {
            assert_eq!(loaded.save(), sim.save());
        }
    }
}
