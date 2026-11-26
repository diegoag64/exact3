use exact_game_core::{
    data::{dropped, renamed},
    *,
};
const OLD: Identity = Identity {
    logic: 41,
    content: 1,
};
const NOW: Identity = Identity {
    logic: 42,
    content: 2,
};
mod old {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Library(pub u32);
    components! { resources: [Library] }
    pub struct Build;
    impl Game for Build {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .computed::<Library, ()>(|_| Library(7))
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}
#[derive(Clone, Copy, Default, Data)]
#[data(name = "content.CurrentLibrary")]
struct Library(u32);
components! { resources: [Library] }
struct Build<const DROP: bool, const BYPASS: bool = false>;
impl<const D: bool, const B: bool> Game for Build<D, B> {
    type Args = ();
    fn registration() -> Registration {
        let r = if D {
            Registration::new()
        } else {
            Registration::new()
                .list(list())
                .computed::<Library, ()>(|_| Library(9))
        };
        r.continues(
            NOW,
            OLD,
            if B {
                vec![]
            } else if D {
                vec![dropped(old::Library::ID)]
            } else {
                vec![renamed(old::Library::ID, Library::ID)]
            },
        )
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn accept<const D: bool, const B: bool>() -> Result<(), String> {
    let bytes = Sim::new::<old::Build>((), 0, OLD).unwrap().save();
    let plain = Sim::load::<Build<D, B>>(&bytes).map_err(|e| e.to_string())?;
    let (reported, _) = Sim::load_reported::<Build<D, B>>(&bytes).map_err(|e| e.to_string())?;
    assert_eq!(plain.save(), reported.save());
    assert_eq!(Sim::identity_of(&plain.save()).unwrap(), NOW);
    if !D {
        assert_eq!(plain.world().resource::<Library>().0, 9);
    }
    Ok(())
}
#[test]
fn dropped_content_loads_through_both_paths() {
    accept::<true, false>().unwrap();
}
#[test]
fn renamed_content_loads_through_both_paths() {
    accept::<false, false>().unwrap();
}
#[test]
#[cfg(debug_assertions)]
fn seeded_content_header_bypass_is_refused() {
    assert!(accept::<true, true>().is_err());
    assert!(accept::<false, true>().is_err());
}

mod supplied {
    use super::*;
    pub struct Earlier;
    impl Game for Earlier {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(old::list())
                .supplied::<old::Library>(|v, _| Ok(v))
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    pub struct Current<const DROP: bool>;
    impl<const D: bool> Game for Current<D> {
        type Args = ();
        fn registration() -> Registration {
            let r = if D {
                Registration::new()
            } else {
                Registration::new()
                    .list(list())
                    .supplied::<Library>(|v, _| Ok(v))
            };
            r.continues(
                NOW,
                OLD,
                if D {
                    vec![dropped(old::Library::ID)]
                } else {
                    vec![renamed(old::Library::ID, Library::ID)]
                },
            )
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    fn check<const D: bool>() {
        let source = Content::default();
        let a = source.add(data::encode(&old::Library(7)));
        let b = source.add(data::encode(&old::Library(9)));
        let mut old =
            Sim::new_with::<Earlier>((), 0, OLD, &source, &[(old::Library::ID, a)]).unwrap();
        old.input(InputEvent {
            at: Tick(1),
            player: Player(0),
            kind: InputKind::Content {
                resource: old::Library::ID,
                digest: b,
            },
        })
        .unwrap();
        let saved = old.save();
        let mut plain = Sim::load_with::<Current<D>>(&saved, &source).unwrap();
        let mut reported = Sim::load_reported_with::<Current<D>>(&saved, Some(&source))
            .unwrap()
            .0;
        assert_eq!(plain.save(), reported.save());
        plain.step(2);
        reported.step(2);
        assert_eq!(plain.hash(), reported.hash());
        if !D {
            assert_eq!(plain.world().resource::<Library>().0, 9);
        }
        let again = Sim::load_with::<Current<D>>(&plain.save(), &source).unwrap();
        assert_eq!(again.hash(), plain.hash());
    }
    #[test]
    fn rename_reaches_queued_content() {
        check::<false>();
    }
    #[test]
    fn drop_reaches_queued_content() {
        check::<true>();
    }
}
