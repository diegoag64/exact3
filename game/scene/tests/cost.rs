//! A resolve's cost laws (LLP 1183.004 §7; LLP 1177.010 W10), at generated scenes
//! of 1,000 and 8,000 prefab instances, each bound stated before the run:
//!
//! - Resolving decodes and hashes the bundle's bytes once.
//! - Under the build's own schema, converting reads and writes no byte; under a
//!   schema it evolves from, it reads each baked byte of a converted column's row
//!   once and writes each resolved byte once.
//! - A walk reads each row under the build's own schema once, and each filled
//!   row with holes once more, to find each hole at its path.
//! - Validation decodes each resolved row byte once, with eight bytes for each
//!   entity hole and the probe's field bytes for each parameter hole.
//! - Each count is added by the pass that did the work, as it ran: a pass run
//!   twice counts twice.
//! - The tick that admits an edit decodes and hashes no content byte; a restore
//!   across an edit resolves nothing; a load runs `setup` zero times.

#![cfg(not(target_arch = "wasm32"))]
#![cfg(debug_assertions)]

use crate::common;

use common::*;
use exact_game_core::data::encode;
use exact_game_core::{
    Component, Content, Game, Identity, InputEvent, InputKind, Player, Sim, Tick,
};
use exact_game_scene::{Bundle, Scenes, Source};

const SIZES: [usize; 2] = [1_000, 8_000];

fn generated(n: usize) -> String {
    let mut text = String::from(
        "prefab lamp(Lit)\n  entity\n    Spot { inner: $inner, level: 3, target: some(some(@)) }\n    Tags { xs: $tags }\n\nscene big\n",
    );
    for i in 0..n {
        text += &format!("  use lamp lamp.{i} {{ inner: {{ x: {i}, y: 0 }}, tags: [\"cd\"] }}\n");
    }
    text + "\ntable of Row\n  a { xs: [\"ab\"] }\n"
}

/// What a resolve's passes take of a bundle, from its bytes: the filled rows
/// validation decodes (every row's literal, eight for each entity hole, and the
/// probe's field bytes for each parameter hole: `inner`, eight bytes or twelve
/// in the build that added a field, and `tags` four), those of rows with holes,
/// which a walk finds each hole in again, and the tables' rows.
fn filled(scenes: &Scenes, inner: u64) -> (u64, u64, u64) {
    let bundle = scenes.bundle();
    let tables = bundle.tables.iter().map(|t| t.rows.len() as u64).sum();
    let (mut all, mut holed) = (0, 0);
    for (p, part) in bundle.parts.iter().enumerate() {
        for r in 0..part.rows.len() {
            let holes = part.holes.iter().filter(|h| h.row == r as u32);
            let probes: u64 = holes
                .clone()
                .map(|hole| match hole.source {
                    Source::Param(0) => inner,
                    Source::Param(_) => 4,
                    _ => 8,
                })
                .sum();
            let bytes = scenes.literal(p, r).len() as u64 + probes;
            all += bytes;
            holed += if holes.count() > 0 { bytes } else { 0 };
        }
    }
    (all, holed, tables)
}

/// The baked and the resolved bytes of the rows of column `column`.
fn converted(scenes: &Scenes, column: u16) -> (u64, u64) {
    let (mut baked, mut resolved) = (0, 0);
    for (p, part) in scenes.bundle().parts.iter().enumerate() {
        for (r, row) in part
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.column == column)
        {
            baked += row.bytes.len() as u64;
            resolved += scenes.literal(p, r).len() as u64;
        }
    }
    (baked, resolved)
}

fn column(bundle: &Bundle, name: &str) -> u16 {
    let id = exact_game_core::data::fnv1a(name.as_bytes());
    bundle
        .schemas
        .iter()
        .position(|s| s.id == id)
        .expect("a carried column") as u16
}

fn resolve_laws<const SEED: u8>() {
    let mut per = Vec::new();
    for n in SIZES {
        let bundle = baked::<a::G, a::Authored>(&generated(n));
        let (spot, tags) = (column(&bundle, "probe.Spot"), column(&bundle, "probe.Tags"));
        let own = resolver::<a::Authored, SEED>()(
            Scenes::new(bundle.clone()),
            &a::G::<0>::registration(),
        )
        .expect("its own build");
        let work = own.work();
        let (all, holed, tables) = filled(&own, 8);
        let rows = converted(&own, spot).0 + converted(&own, tags).0;
        assert_eq!(
            (work.read, work.written),
            (0, 0),
            "{n}: under its own schema nothing is converted"
        );
        assert_eq!(
            work.walked,
            rows + tables + holed,
            "{n}: each row walked once, and once more filled where it has holes"
        );
        assert_eq!(
            work.validated,
            all + tables,
            "{n}: each filled byte validated once"
        );
        let evolved = resolver::<added::Authored, SEED>()(
            Scenes::new(bundle.clone()),
            &added::G::<0>::registration(),
        )
        .expect("an evolved build");
        let work = evolved.work();
        let (baked, resolved) = converted(&evolved, spot);
        let (all, holed, tables) = filled(&evolved, 12);
        assert_eq!(
            (work.read, work.written),
            (baked, resolved),
            "{n}: each converted byte read and written once"
        );
        let equal = converted(&evolved, tags).0;
        assert_eq!(work.walked, equal + tables + holed, "{n}");
        assert_eq!(work.validated, all + tables, "{n}");
        per.push((n as u64, work.read, work.walked, work.validated));
    }
    // Proportion: the larger is eightfold the smaller but for the prefab and the table.
    let ((n0, r0, w0, v0), (n1, r1, w1, v1)) = (per[0], per[1]);
    for (small, large) in [(r0, r1), (w0, w1), (v0, v1)] {
        assert_eq!((large - small) % (n1 - n0), 0);
    }
}

#[test]
fn a_resolve_reads_writes_and_validates_each_byte_once() {
    resolve_laws::<0>();
}

/// Seed: every row converted, its schema the build's or not.
#[test]
fn seeded_a_resolve_that_converts_rows_of_the_builds_own_schema_is_refused() {
    let refused = std::panic::catch_unwind(resolve_laws::<4>);
    assert!(refused.is_err());
}

/// Seed: every row converted twice, the first pass's output dropped.
#[test]
fn seeded_a_resolve_that_repeats_a_pass_is_refused() {
    let refused = std::panic::catch_unwind(resolve_laws::<6>);
    assert!(refused.is_err());
}

fn lifecycle_laws<const SEED: u8>() {
    for n in SIZES {
        let source = Content::default();
        let bytes = encode(&baked::<a::G, a::Authored>(&generated(n)));
        let first = source.add(bytes.clone());
        let mut other = generated(n);
        other.push_str("  b { xs: [] }\n");
        let second_bytes = encode(&baked::<a::G, a::Authored>(&other));
        let second = source.add(second_bytes.clone());
        let starts = [(Scenes::ID, first)];
        let mut sim =
            Sim::new_with::<a::G<SEED>>((), 7, Identity::default(), &source, &starts).unwrap();
        let started = sim.content_work();
        assert_eq!(
            (started.decoded, started.hashed, started.encoded),
            (bytes.len() as u64, bytes.len() as u64, bytes.len() as u64),
            "{n}: a start resolves each byte once"
        );
        sim.hold_confirmation();
        let before = sim.checkpoint();
        let kind = InputKind::Content {
            resource: Scenes::ID,
            digest: second,
        };
        sim.input(InputEvent {
            at: Tick(1),
            player: Player(0),
            kind,
        })
        .unwrap();
        let queued = sim.content_work();
        assert_eq!(
            queued.decoded - started.decoded,
            second_bytes.len() as u64,
            "{n}: an edit resolves at its input"
        );
        sim.step(2);
        assert_eq!(
            sim.content_work(),
            queued,
            "{n}: the tick that admits an edit decodes and hashes nothing"
        );
        sim.restore(&before).unwrap();
        assert_eq!(
            sim.content_work(),
            queued,
            "{n}: a restore resolves nothing"
        );
        let loaded = Sim::load_with::<a::G<SEED>>(&sim.save(), &source).unwrap();
        assert_eq!(loaded.content_work().setups, 0, "{n}: a load runs no setup");
    }
}

#[test]
fn admission_restore_and_load_resolve_nothing_again() {
    lifecycle_laws::<0>();
}

/// Seeds: an admission that decodes at its tick; a restore that resolves again.
#[test]
fn seeded_an_admission_that_decodes_and_a_restore_that_resolves_are_refused() {
    assert!(std::panic::catch_unwind(lifecycle_laws::<20>).is_err());
    assert!(std::panic::catch_unwind(lifecycle_laws::<21>).is_err());
}

#[test]
#[ignore = "times; run with --ignored --nocapture"]
fn resolve_times() {
    for n in SIZES {
        let bundle = baked::<a::G, a::Authored>(&generated(n));
        let registration = added::G::<0>::registration();
        let at = std::time::Instant::now();
        let _ = exact_game_scene::resolve::<added::Authored>(Scenes::new(bundle), &registration)
            .unwrap();
        println!("{n} instances: converted resolve {:?}", at.elapsed());
    }
    let _ = a::G::<0>::registration;
}
