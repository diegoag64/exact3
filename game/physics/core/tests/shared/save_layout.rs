//! The saved-layout ledger: every saved physics record's layout, with its
//! field defaults, and the codes the saved bytes carry, at the version the
//! reader names. A changed layout, default or code needs a new version, a
//! migration the loader runs, and its check; released rows never change.
use crate::{common::*, CAPABILITY, TIER};
use exact_game_data::{Data, Field, Hasher, Shape, Writer};
use std::collections::BTreeMap;

type Digests = BTreeMap<&'static str, u64>;

/// Hashes a layout: its canonical shape, and the encoding of every field
/// default, through nested records, sequences and variants.
fn layout_digest(shape: &Shape) -> u64 {
    fn defaults(shape: &Shape, hash: &mut Hasher) {
        let fields = |fields: &[Field], hash: &mut Hasher| {
            for field in fields {
                hash.u64(u64::from(field.tag));
                if let Some(default) = field.default {
                    let mut out = Writer::new();
                    default(&mut out);
                    hash.bytes(&out.into_bytes());
                }
                defaults(&field.shape, hash);
            }
        };
        match shape {
            Shape::Seq(item, _) | Shape::Array(item, _) | Shape::Option(item) => {
                defaults(item, hash)
            }
            Shape::Record(record) => fields(&record.fields, hash),
            Shape::Enum(e) => {
                for variant in &e.variants {
                    fields(&variant.fields, hash);
                }
            }
            _ => {}
        }
    }
    let mut out = Writer::new();
    shape.encode(&mut out);
    let mut hash = Hasher::new();
    hash.bytes(&out.into_bytes());
    defaults(shape, &mut hash);
    hash.finish()
}

/// The codes saved bytes carry, by name. Renumbering one changes what an
/// earlier save means without changing its layout.
fn codes() -> Vec<(&'static str, u64)> {
    let table = |source: ShapeSource| match source {
        ShapeSource::Sealed(r) => u64::from(r.table_kind),
        _ => panic!("a sealed reference"),
    };
    vec![
        ("motion_kind.static", u64::from(MotionKind::STATIC)),
        ("motion_kind.kinematic", u64::from(MotionKind::KINEMATIC)),
        ("motion_kind.dynamic", u64::from(MotionKind::DYNAMIC)),
        ("motion.static", Motion::Static as u64),
        ("motion.kinematic", Motion::Kinematic as u64),
        ("motion.dynamic", Motion::Dynamic as u64),
        ("ccd_mode.speculative", u64::from(CcdMode::SPECULATIVE)),
        ("ccd_mode.swept", u64::from(CcdMode::SWEPT)),
        ("ccd_mode.no_sleep", u64::from(NO_SLEEP)),
        ("flags.asleep", u64::from(FLAG_ASLEEP)),
        ("shape_ref.convex", table(ShapeSource::convex(0))),
        ("shape_ref.terrain", table(ShapeSource::terrain(0))),
        ("layout.mark", u64::from(LAYOUT_MARK)),
    ]
}

fn codes_digest(codes: &[(&str, u64)]) -> u64 {
    let mut hash = Hasher::new();
    for (name, code) in codes {
        hash.str(name);
        hash.u64(*code);
    }
    hash.finish()
}

fn observed() -> Digests {
    // Every column a tier can register, the rolling resistance column included.
    let registration = register_rolling(Registration::new());
    let mut layouts = BTreeMap::new();
    for list in registration
        .lists()
        .iter()
        .filter(|list| list.path.starts_with("exact_game_physics"))
    {
        for column in list.columns {
            let kind = (column.kind)(64);
            if let Some(shape) = kind.shape() {
                assert!(layouts.insert(column.name, layout_digest(&shape)).is_none());
            }
        }
        for resource in list.resources {
            assert!(layouts
                .insert(resource.name, layout_digest(&(resource.shape)()))
                .is_none());
        }
    }
    assert!(layouts
        .insert("exact.physics.owed", layout_digest(&Owed::shape()))
        .is_none());
    assert!(layouts
        .insert("exact.physics.codes", codes_digest(&codes()))
        .is_none());
    assert!(layouts.len() > 20);
    layouts
}

#[derive(Clone, Copy)]
struct Layout {
    name: &'static str,
    version: u32,
    digest: u64,
}

const LEDGER: &str = include_str!("../../saved-layouts.txt");

/// The released rows: the ledger's first rows, both tiers', and their
/// digest. They never change; a changed layout appends a row.
const RELEASED: (usize, u64) = (46, 0xddd4_28c9_e68b_938d);

fn rows(ledger: &str) -> Vec<&str> {
    ledger
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .collect()
}

fn released_digest(ledger: &str) -> u64 {
    let mut hash = Hasher::new();
    for row in rows(ledger).iter().take(RELEASED.0) {
        hash.str(row);
    }
    hash.finish()
}

fn recorded(ledger: &'static str) -> Vec<Layout> {
    rows(ledger)
        .into_iter()
        .filter_map(|line| {
            let columns: Vec<_> = line.split_whitespace().collect();
            let [tier, name, version, digest] = columns.as_slice() else {
                panic!("bad saved layout row {line:?}");
            };
            (*tier == TIER).then(|| Layout {
                name,
                version: version.parse().expect("layout version"),
                digest: u64::from_str_radix(digest, 16).expect("layout digest"),
            })
        })
        .collect()
}

/// For each migration the loader runs, the check that loads a save of the
/// older layout through it and compares the accepted continuation.
#[allow(clippy::type_complexity)]
const VERIFIED: &[(u32, fn() -> Result<(), String>)] = &[];

fn violations(ledger: &'static str, rows: &[Layout], observed: &Digests) -> Vec<String> {
    let mut failures = Vec::new();
    if released_digest(ledger) != RELEASED.1 {
        failures.push(format!(
            "released rows changed (digest {:016x}); append a version instead",
            released_digest(ledger)
        ));
    }
    let mut latest: BTreeMap<&str, Layout> = BTreeMap::new();
    for &row in rows {
        let previous = latest.insert(row.name, row);
        let from = previous.map_or(0, |old| old.version);
        if from.checked_add(1) != Some(row.version) {
            failures.push(format!(
                "{}: expected a version after v{from}, found v{}",
                row.name, row.version
            ));
        }
    }
    let newest = rows.iter().map(|row| row.version).max().unwrap_or(1);
    if newest != LAYOUT_VERSION {
        failures.push(format!(
            "the ledger reaches layout v{newest}; the reader is at v{LAYOUT_VERSION}"
        ));
    }
    for from in 1..newest.max(LAYOUT_VERSION) {
        if !MIGRATIONS.iter().any(|m| m.from == from) {
            failures.push(format!("the loader has no migration from v{from}"));
        }
        match VERIFIED.iter().find(|(v, _)| *v == from) {
            Some((_, verify)) => {
                if let Err(why) = verify() {
                    failures.push(format!("migration from v{from}: {why}"));
                }
            }
            None => failures.push(format!("migration from v{from} has no check")),
        }
    }
    for (name, digest) in observed {
        match latest.remove(name) {
            Some(row) if row.digest != *digest => {
                failures.push(format!("{name}: layout changed at v{}", row.version));
            }
            None => failures.push(format!("{name}: missing saved layout")),
            _ => {}
        }
    }
    failures.extend(
        latest
            .keys()
            .map(|name| format!("{name}: saved layout missing from registration")),
    );
    failures
}

#[test]
#[ignore = "prints the layout identities from this build"]
fn record_layouts() {
    for (name, digest) in observed() {
        println!("{TIER} {name} 1 {digest:016x}");
    }
    println!("released {:016x}", released_digest(LEDGER));
}

#[test]
fn every_owned_saved_layout_matches_its_version() {
    let observed = observed();
    let failures = violations(LEDGER, &recorded(LEDGER), &observed);
    assert!(failures.is_empty(), "{failures:#?}");
    println!(
        "{TIER}: {} registered layouts and the codes",
        observed.len()
    );
}

fn owed_with(edit: impl FnOnce(&mut exact_game_data::Record)) -> u64 {
    let mut shape = Owed::shape();
    let Shape::Record(record) = &mut shape else {
        panic!("the owed record is a struct");
    };
    edit(record);
    layout_digest(&shape)
}

#[test]
fn seeded_layout_changes_are_refused() {
    let name = "exact.physics.owed";
    let changed = |seen: Digests| violations(LEDGER, &recorded(LEDGER), &seen);
    // A field at another tag, all its types and names intact.
    let mut seen = observed();
    seen.insert(name, owed_with(|r| r.fields[0].tag += 100));
    assert_eq!(changed(seen), [format!("{name}: layout changed at v1")]);
    // A default that writes other bytes for a field an older save lacks.
    fn other_default(w: &mut Writer) {
        true.encode(w);
    }
    let mut seen = observed();
    seen.insert(
        name,
        owed_with(|r| r.fields[0].default = Some(other_default)),
    );
    assert_eq!(changed(seen), [format!("{name}: layout changed at v1")]);
    // A renumbered motion code.
    let mut renumbered = codes();
    renumbered[2].1 = 3;
    let mut seen = observed();
    seen.insert("exact.physics.codes", codes_digest(&renumbered));
    assert_eq!(
        changed(seen),
        ["exact.physics.codes: layout changed at v1".to_string()]
    );
    // A released row replaced in place with the changed layout's digest.
    let digest = owed_with(|r| r.fields[0].tag += 100);
    let edited: &'static str = Box::leak(
        LEDGER
            .lines()
            .map(
                |line| match line.split_whitespace().collect::<Vec<_>>()[..] {
                    [tier, n, "1", _] if tier == TIER && n == name => {
                        format!("{tier} {n} 1 {digest:016x}")
                    }
                    _ => line.to_string(),
                },
            )
            .collect::<Vec<_>>()
            .join("\n")
            .into_boxed_str(),
    );
    let mut seen = observed();
    seen.insert(name, digest);
    let refused = violations(edited, &recorded(edited), &seen);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].starts_with("released rows changed"),
        "{refused:?}"
    );
    // The same change appended as v2, with no migration the loader runs.
    let mut seen = observed();
    seen.insert(name, digest);
    let mut rows = recorded(LEDGER);
    rows.push(Layout {
        name,
        version: 2,
        digest,
    });
    assert_eq!(
        violations(LEDGER, &rows, &seen),
        [
            format!("the ledger reaches layout v2; the reader is at v{LAYOUT_VERSION}"),
            "the loader has no migration from v1".to_string(),
            "migration from v1 has no check".to_string(),
        ]
    );
}

/// A save of a later layout, its tier blob marked with version 2, is refused
/// through `Sim::load` by name, and so is an unmarked blob this layout cannot
/// read; the unmarked save of this layout loads.
#[test]
fn a_save_of_an_unknown_layout_version_is_refused_by_name() {
    let mut sim = scene();
    sim.edit(|w| {
        floor(w);
        body(w, 0., 1., MotionKind::DYNAMIC, circle(0.5));
    });
    sim.step(2);
    let save = sim.save();
    // The save ends with its capability section: no capability saved anything.
    assert_eq!(save[save.len() - 4..], [0; 4], "a save with no tier blob");
    let with_blob = |blob: &[u8]| {
        let mut bytes = save[..save.len() - 4].to_vec();
        bytes.extend(1u32.to_le_bytes());
        bytes.extend((CAPABILITY.len() as u32).to_le_bytes());
        bytes.extend(CAPABILITY.as_bytes());
        bytes.extend((blob.len() as u32).to_le_bytes());
        bytes.extend(blob);
        bytes
    };
    let mut owed = Writer::new();
    Owed::default().encode(&mut owed);
    let owed = owed.into_bytes();
    let unmarked = with_blob(&owed);
    assert!(Sim::load::<Scene>(&unmarked).is_ok(), "an unmarked v1 blob");
    let mut marked = vec![LAYOUT_MARK];
    marked.extend(2u32.to_le_bytes());
    marked.extend(&owed);
    let refused = Sim::load::<Scene>(&with_blob(&marked))
        .err()
        .expect("v2 refused");
    let text = format!("{refused}");
    assert!(
        text.contains("a physics layout version this reader knows"),
        "{text}"
    );
    println!("v2 refused: {text}");
}
