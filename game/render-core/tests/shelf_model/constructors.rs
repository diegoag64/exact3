//! Each ready-only constructor draws arrived content and identifies an early look's refusal.
use super::*;
use std::panic::catch_unwind;

fn draw(kind: u8, ready: bool, wait: bool) -> LookReport {
    let bytes = record::write_picture(
        [2, 2],
        Sampling::Nearest,
        0,
        record::Cut::Grid { cols: 1, rows: 1 },
        &[40, 180, 60, 255].repeat(4),
    );
    let mut hash = data::Hasher::new();
    hash.bytes(&bytes);
    let digest = hash.finish();
    let entry = Entry {
        handle: 10,
        digest,
        group: START,
        bytes: bytes.len() as u32,
        kind: Kind::Picture,
        place: if kind == 0 {
            Place::Nearest
        } else {
            Place::Own
        },
        sampling: Sampling::Nearest,
        border: 0,
        layer: if kind == 0 { 0 } else { u32::MAX },
        origin: [0, 0],
        size: [2, 2],
        cells: Cells::Grid([1, 1]),
        keepers: u32::from(kind != 0),
    };
    let shelf = Shelf::default();
    let mut arrival = Arrival::begin(
        &shelf,
        catalogue::write(2, [u32::from(kind == 0), 0], &[entry], &[]),
        4096,
    )
    .unwrap();
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    match kind {
        0 => renderer.add(if wait {
            Sprites::without_atlas().pictures_with::<true>(&shelf)
        } else {
            Sprites::without_atlas().pictures_with::<false>(&shelf)
        }),
        1 => renderer.add(if wait {
            Sprites::kept_with::<true>(&shelf, Texture(10))
        } else {
            Sprites::kept_with::<false>(&shelf, Texture(10))
        }),
        _ => renderer.add(if wait {
            Tiles::of_with::<true>(&shelf, Texture(10))
        } else {
            Tiles::of_with::<false>(&shelf, Texture(10))
        }),
    }
    if ready {
        arrival.record(digest, bytes).unwrap();
        arrival
            .step(&mut |target, rect, bytes| {
                exact_game_2d::write_rows(&mut renderer, target, rect, bytes)
            })
            .unwrap();
    }
    let mut sim = Sim::new::<Pictures>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    assert!(renderer.pending_scopes(0).is_empty() || wait);
    renderer.report(&sim, &view, 1.0)
}
fn refused(kind: u8, wait: bool) -> Result<(), &'static str> {
    let Err(payload) = catch_unwind(|| draw(kind, false, wait)) else {
        return Err("unready constructor accepted its look");
    };
    if let Some(refusal) = payload.downcast_ref::<data::refusal::Refusal>() {
        return if refusal.code == "E0217" && refusal.arguments.is_empty() {
            Ok(())
        } else {
            Err("wrong delivery refusal")
        };
    }
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    if message == "E0217: a sprite picture is not ready: use pictures_with::<true> or kept_with::<true>, or write its shelf before the first look" {
        Ok(())
    } else {
        Err("missing E0217 or its remedy")
    }
}
fn check(kind: u8) {
    let report = draw(kind, true, false);
    assert_eq!(report.seen.len(), if kind == 2 { 1 } else { 2 });
    assert!(report
        .seen
        .iter()
        .all(|r| r.placed.tint == [40, 180, 60, 255]));
    refused(kind, false).unwrap();
}
#[test]
fn sprites_require_a_ready_shelf() {
    check(0);
}
#[test]
fn kept_sprites_require_a_ready_shelf() {
    check(1);
}
#[test]
fn tiles_require_a_ready_shelf() {
    check(2);
}
#[test]
#[cfg(debug_assertions)]
fn each_constructor_check_refuses_a_waiting_seed() {
    for kind in 0..3 {
        assert_eq!(
            refused(kind, true),
            Err("unready constructor accepted its look")
        );
    }
}
