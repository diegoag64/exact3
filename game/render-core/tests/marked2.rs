//! Renderer row visits are exactly the changed or removed poses, at two world sizes.
#![cfg(debug_assertions)]

use crate::common;
use common::*;
use exact_game_core::*;
use exact_game_render_core::RenderFault;
fn visits(fault: Option<RenderFault>) -> Check {
    for n in [1_000, 64_000] {
        let (mut sim, mut view) = (stage(n), view(256, 256));
        let mut r = renderer(fault);
        advance(&mut r, &mut sim, &mut [&mut view], 2);
        r.frame(&sim, &view, 1.0, target(0, 1));
        let entities: Vec<_> = (0..10).map(|i| actor(&sim, i * (n / 10))).collect();
        for removed in [false, true] {
            sim.edit(|w| {
                for e in &entities {
                    if removed {
                        w.remove::<Transform>(*e);
                    } else {
                        w.require_mut::<Transform>(*e).0.translation.x += 1.0;
                    }
                }
            });
            sim.present(&Settings::default());
            sim.view(&mut view, &Settings::default());
            let before = r.counters();
            r.sync(&sim, &[&view]);
            let visits = r.counters().pose_rows_visited - before.pose_rows_visited;
            ensure!(
                visits == 10,
                "N={n} removed={removed}: {visits} rows visited for 10 marks"
            );
            eprintln!("N={n} removed={removed}: {visits} rows visited");
        }
    }
    Ok(())
}
// The renderer's counters exist in development builds only.
#[cfg(debug_assertions)]
#[test]
fn ten_pose_marks_visit_ten_renderer_rows() {
    visits(None).unwrap();
}
#[cfg(debug_assertions)]
// The renderer's counters exist in development builds only.
#[cfg(debug_assertions)]
#[test]
fn seeded_span_walk_is_refused() {
    refused(
        visits(Some(RenderFault::RemovedSpans)),
        "rows visited for 10 marks",
    );
}
