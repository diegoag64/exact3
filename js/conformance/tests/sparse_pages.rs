//! One test per process so live allocation measures just the sparse heap.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
#[path = "support/allocation_counter.rs"]
mod counter;

use counter::LIVE;
use exact_js_conformance::LocalHost;
use exact_js_vm::{JsValue as V, Realm};
use exact_js_vm_api::{Failure, JsRealm, LimitKind, Limits};
use std::sync::atomic::Ordering::Relaxed;

const MIB: usize = 1 << 20;

// A reservation larger than the available budget sweeps before it refuses.
// The built-in caller has not published any allocation.
fn sweep(realm: &mut Realm) {
    assert_eq!(
        realm.builtin_reserve(usize::MAX),
        Err(Failure::Limit(LimitKind::Heap))
    );
}

#[test]
fn grown_records_pin_free_page_slots() {
    for pages in [31, 255, 4000] {
        // Keep the driver's handles outside the allocator reading.
        let mut pins = Vec::with_capacity(pages);
        let baseline = LIVE.load(Relaxed);
        let at_cap = Limits {
            heap_bytes: 64 * MIB,
            call_fuel: 1 << 36,
            ..Default::default()
        };
        // Only the largest dense population needs a higher setup limit.
        let setup = Limits {
            heap_bytes: if pages == 4000 { 256 * MIB } else { 64 * MIB },
            ..at_cap
        };
        let mut realm = Realm::new(setup, Default::default());
        for _ in 0..pages {
            let pin = realm.regexp_array(&[]).unwrap();
            realm.builtin_root(pin).unwrap();
            pins.push(pin);
        }
        realm
            .regexp_scope(|r, _| {
                let mut groups = Vec::new();
                for _ in 0..pages {
                    let group = r.regexp_scope(|r, _| {
                        // A group is a large record, outside the filler size class.
                        let mut group = vec![V::NULL];
                        for _ in 0..512 {
                            let filler = r.regexp_array(&[V::NULL; 3])?;
                            r.builtin_root(filler)?;
                            group.push(filler);
                        }
                        r.regexp_array(&group)
                    })?;
                    r.builtin_root(group)?;
                    groups.push(group);
                }
                for group in groups {
                    r.regexp_set(group, b"1", V::NULL, &mut LocalHost)?;
                }
                sweep(r);
                for &pin in &pins {
                    r.regexp_set(pin, b"length", V::number(3.0), &mut LocalHost)?;
                }
                Ok(())
            })
            .unwrap();
        sweep(&mut realm);
        for &pin in &pins {
            assert_eq!(realm.array_length(pin).unwrap(), 3);
        }
        let measure = |phase: &str, realm: &Realm| {
            let live = LIVE.load(Relaxed) - baseline;
            let charge = realm.charged_bytes();
            let sparse_bound = charge + 4096 * pages + 80 * 1024;
            eprintln!("pinned pages {pages} after {phase}: live {live}, charge {charge}, sparse bound {sparse_bound}, ordinary bound {}", charge + charge * 15 / 100 + 256 * 1024);
            // Each pin holds a page, a table row, a handle and a root.
            // The empty page-table rows together cost less than one more page.
            let pinned_charge = pages * (16384 + 320 + 64 + 8);
            assert!((pinned_charge..pinned_charge + 16384).contains(&charge));
            assert!(charge <= 64 * MIB);
            assert!(live <= sparse_bound);
        };
        measure("sweep", &realm);
        if setup.heap_bytes > 64 * MIB {
            let charge = realm.charged_bytes();
            let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
            drop(realm);
            let mut restored = Realm::from_checkpoint(&image, at_cap).unwrap();
            drop(image);
            for &pin in &pins {
                restored.builtin_root(pin).unwrap();
            }
            sweep(&mut restored);
            assert_eq!(restored.charged_bytes(), charge);
            assert!(pins.iter().all(|&pin| restored.array_length(pin) == Ok(3)));
            measure("64 MiB restore and sweep", &restored);
        }
    }
}
