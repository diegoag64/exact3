use super::*;

#[test]
fn sparse_scope_pages_follow_used_indexes_and_keep_entries_in_place() {
    for high in [8_000, 64_000, u32::MAX - 1] {
        let mut table = ScopeTable::default();
        *table.entry(high) = Some(Scope::default());
        table.resize(high, true, false);
        let address = table.entry(high) as *const Option<Scope>;
        for index in 0..512 {
            *table.entry(index) = Some(Scope::default());
            table.resize(index, true, false);
        }
        assert_eq!(table.pages, [high / 512, 0]);
        assert_eq!(table.entry(high) as *const Option<Scope>, address);
        table
            .entry(high)
            .as_mut()
            .unwrap()
            .reads
            .other
            .push(Dep::Tick);
        assert_eq!(table.entry(high).as_ref().unwrap().reads.other, [Dep::Tick]);
        assert_eq!(table.entry(high) as *const Option<Scope>, address);
    }
}

#[cfg(debug_assertions)]
mod shrinking {
    use super::*;
    use crate::*;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct Member;
    #[derive(Clone, Copy, Default, Data)]
    struct Amount(u32);
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Seen(u32);
    components! { saved: [Member], resources: [Amount], looks: [Seen], }
    struct Shrinking;
    impl Game for Shrinking {
        type Args = u32;
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, n: &u32) {
            w.insert_resource(Amount(0));
            for _ in 0..*n {
                w.spawn(Member);
            }
        }
        fn tick(_: &mut World, _: &Input, _: &u32) {}
        fn present(w: &Read, p: &mut Present, settings: &Settings) {
            p.each::<Member>(w, |_, _, out| {
                out.look(Seen(if settings.dark {
                    0
                } else {
                    w.resource::<Amount>().0
                }));
            });
        }
    }

    #[cfg(debug_assertions)]
    fn retained(g: &Group) -> usize {
        let mut bytes = g.scopes.retained_bytes();
        for page in &g.scopes.pages {
            for i in page * 512..page * 512 + 512 {
                if let Some(scope) = g.scopes.get(i) {
                    bytes += scope.rows.capacity() * std::mem::size_of::<RowKey>();
                    bytes += scope.reads.own.capacity() * 8;
                    bytes += scope.reads.other.capacity() * std::mem::size_of::<Dep>();
                }
            }
        }
        bytes
    }
    #[cfg(debug_assertions)]
    fn storage(n: u32, seed: bool) -> bool {
        let mut sim = Sim::new::<Shrinking>(n, 1, Identity::default()).unwrap();
        sim.present(&Settings::default());
        let before = retained(&sim.scopes.groups[0]);
        if seed {
            sim.inject_present(PresentFault::RetainStorage);
        }
        sim.edit(|w| {
            for i in n / 8..n {
                w.remove::<Member>(Entity {
                    index: i,
                    generation: 0,
                });
            }
        });
        sim.present(&Settings::default());
        let g = &sim.scopes.groups[0];
        let after = retained(g);
        let (pages, peak) = (g.scopes.pages.len(), g.users.peak());
        let live = g.users.iter().count();
        sim.reset_counters();
        sim.present(&Settings {
            increased_contrast: true,
            ..Settings::default()
        });
        let visits = sim.present_work().full_slots;
        // Each reverse-index vector has capacity at most twice its insertion peak;
        // rebuilding below a quarter holds its spare slots below eight per live key.
        println!("storage N={n} seeded={seed} scope_bytes={before}->{after} pages={pages} reverse_live={live} reverse_peak={peak} full_slots={visits}");
        let ok = pages == n as usize / 8 / 512
            && after <= before / 4
            && peak <= 4 * live
            && visits <= u64::from(n / 8);
        sim.present(&Settings {
            dark: true,
            ..Settings::default()
        });
        let g = &sim.scopes.groups[0];
        ok && g.users.is_empty() && g.users.peak() == 0
    }
    #[cfg(debug_assertions)]
    #[test]
    fn empty_scope_pages_and_reverse_storage_follow_live_members() {
        for n in [8_192, 65_536] {
            assert!(storage(n, false));
        }
    }
    #[cfg(debug_assertions)]
    #[test]
    fn seeded_retained_scope_pages_and_index_spare_storage_are_refused() {
        for n in [8_192, 65_536] {
            assert!(!storage(n, true));
        }
    }
}
