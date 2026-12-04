//! Conservative visibility autopsy over [`LookReport`] (LLP 1183.015 A2).
//!
//! Reads only the facts `LookReport` already records (`seen`, `rejected`, screen
//! rectangles, depth) for both [`Owner::Entity`] and [`Owner::Instance`] targets.
//! No software rasterizer is introduced (LLP 1183 D14); absence from both lists
//! honestly reports [`VisibilityVerdict::AbsentFromReport`] rather than guessing
//! whether `present` omitted the look or a perspective producer dropped placement
//! behind the camera.

use crate::LookTarget;
use exact_game_core::Owner;
use exact_game_render_core::{LookReport, Seen};

/// Off-screen edge flags when a projected rectangle does not intersect the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipEdges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

/// Actionable diagnosis for why a [`LookTarget`] is or is not visible in a [`LookReport`].
#[derive(Clone, Debug, PartialEq)]
pub enum VisibilityVerdict {
    /// Target was placed inside the viewport with non-zero extent and no nearer
    /// `Seen` rectangle fully covered it.
    Visible {
        producer: &'static str,
        rect: [f32; 4],
        depth: f32,
        area_fraction: f32,
    },
    /// Producer explicitly rejected the target before allocating a draw record.
    RejectedByProducer {
        producer: &'static str,
        reason: &'static str,
    },
    /// Target appeared in `seen` with zero or inverted screen area.
    ZeroExtent {
        producer: &'static str,
        rect: [f32; 4],
    },
    /// Target appeared in `seen`, but its rectangle lies completely outside `[0..w, 0..h]`.
    OffScreen {
        producer: &'static str,
        rect: [f32; 4],
        edges: ClipEdges,
    },
    /// A nearer `Seen` bounding rectangle covers the target's visible portion.
    /// Because bounding boxes are conservative (transparent or skinned silhouettes
    /// may still show through), `conservative` is always `true`.
    LikelyOccluded {
        producer: &'static str,
        rect: [f32; 4],
        depth: f32,
        by: Owner,
        by_producer: &'static str,
        depth_delta: f32,
        conservative: bool,
    },
    /// Target appeared in neither `seen` nor `rejected`: either `present` did not
    /// declare a look for it, or its producer omitted placement (for example, when
    /// a bounding corner lay behind a perspective camera).
    AbsentFromReport,
}

fn target_matches_owner(target: &LookTarget, owner: &Owner) -> bool {
    match (target, owner) {
        (LookTarget::Entity(a), Owner::Entity(b)) => a == b,
        (
            LookTarget::Instance { scope, key },
            Owner::Instance {
                scope: o_scope,
                key: o_key,
            },
        ) => scope == o_scope && key.as_slice() == o_key.as_ref(),
        _ => false,
    }
}

fn rect_area(r: [f32; 4]) -> f32 {
    (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0)
}

fn rect_intersection(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// Diagnoses the visibility of `target` in `report` using conservative `LookReport` facts.
pub fn why_invisible(report: &LookReport, target: &LookTarget) -> VisibilityVerdict {
    if let Some(rej) = report
        .rejected
        .iter()
        .find(|r| target_matches_owner(target, &r.owner))
    {
        return VisibilityVerdict::RejectedByProducer {
            producer: rej.producer,
            reason: rej.reason,
        };
    }

    let matching: Vec<&Seen> = report
        .seen
        .iter()
        .filter(|s| target_matches_owner(target, &s.owner))
        .collect();
    if matching.is_empty() {
        return VisibilityVerdict::AbsentFromReport;
    }

    // Pick the nearest / largest matching record if an owner emits multiple parts.
    let best = matching
        .iter()
        .copied()
        .max_by(|a, b| {
            a.placed
                .depth
                .total_cmp(&b.placed.depth)
                .then_with(|| rect_area(a.placed.rect).total_cmp(&rect_area(b.placed.rect)))
        })
        .expect("matching is non-empty");

    let rect = best.placed.rect;
    let width = rect[2] - rect[0];
    let height = rect[3] - rect[1];
    if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
        return VisibilityVerdict::ZeroExtent {
            producer: best.producer,
            rect,
        };
    }

    let vw = report.pixels[0] as f32;
    let vh = report.pixels[1] as f32;
    let view_rect = [0.0, 0.0, vw, vh];
    let visible_rect = rect_intersection(rect, view_rect);
    let visible_area = rect_area(visible_rect);
    if visible_area <= 0.0 {
        return VisibilityVerdict::OffScreen {
            producer: best.producer,
            rect,
            edges: ClipEdges {
                left: rect[2] <= 0.0,
                right: rect[0] >= vw,
                top: rect[3] <= 0.0,
                bottom: rect[1] >= vh,
            },
        };
    }

    // `Placed::depth` is 1.0 nearest, 0.0 farthest (render-core/src/report.rs).
    // Check if any nearer non-matching record covers >= 98% of the visible rect.
    for other in &report.seen {
        if target_matches_owner(target, &other.owner) {
            continue;
        }
        let nearer = other.placed.layer > best.placed.layer
            || (other.placed.layer == best.placed.layer
                && other.placed.depth > best.placed.depth + 1e-5);
        if !nearer {
            continue;
        }
        let cover = rect_area(rect_intersection(visible_rect, other.placed.rect));
        if cover >= visible_area * 0.98 {
            return VisibilityVerdict::LikelyOccluded {
                producer: best.producer,
                rect,
                depth: best.placed.depth,
                by: other.owner.clone(),
                by_producer: other.producer,
                depth_delta: other.placed.depth - best.placed.depth,
                conservative: true,
            };
        }
    }

    let view_area = (vw * vh).max(1.0);
    VisibilityVerdict::Visible {
        producer: best.producer,
        rect,
        depth: best.placed.depth,
        area_fraction: visible_area / view_area,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::{
        components, math::Pose, Camera, Data, Game, Identity, Input, Lens, Present, Read,
        Registration, Settings, Sim, Size, View, ViewId, ViewTick, World,
    };
    use exact_game_render_core::{
        Changes, Draw, Pass, Pipeline, Placed, Producer, Records, Registrar, Renderer, Reported,
        Role, ViewMath,
    };

    #[derive(Clone, Copy, PartialEq, Data)]
    struct BoxLook {
        rect: [f32; 4],
        depth: f32,
        reject: bool,
        drop_place: bool,
    }

    #[derive(Clone, Copy, PartialEq, Data)]
    struct Item {
        rect: [f32; 4],
        depth: f32,
        reject: bool,
        drop_place: bool,
        use_instance: bool,
        declare: bool,
        key: u32,
    }

    components! {
        saved: [Item],
        looks: [BoxLook],
    }

    struct TestProducer {
        items: Vec<BoxLook>,
        rejected: Vec<(Owner, &'static str)>,
    }

    impl TestProducer {
        fn new() -> Self {
            Self {
                items: Vec::new(),
                rejected: Vec::new(),
            }
        }
    }

    impl Producer for TestProducer {
        fn register(&mut self, registrar: &mut Registrar<'_>) {
            registrar.name("test-box");
            registrar.look::<BoxLook>();
            registrar.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
        }

        fn sync(&mut self, changes: &Changes<'_>, records: &mut Records<'_>) {
            for (owner, look) in changes.of::<BoxLook>() {
                match look {
                    Some(l) if l.reject => {
                        self.rejected.push((owner.clone(), "missing material"));
                    }
                    Some(l) => {
                        let idx = self.items.len() as u32;
                        self.items.push(*l);
                        let mut draw = Draw::new(0);
                        draw.words = [idx, 0];
                        records.set(owner, 0, draw);
                    }
                    None => {
                        records.remove(owner, 0);
                    }
                }
            }
        }

        fn draw(&self, _: Role, _: &mut Pass<'_>) {}

        fn report(&self, _: &ViewMath, reported: &mut Reported<'_>) {
            for (owner, reason) in &self.rejected {
                reported.reject(owner, reason);
            }
            reported.each(|posed| {
                let idx = posed.record.words[0] as usize;
                let item = self.items[idx];
                if item.drop_place {
                    return None;
                }
                Some(Placed::new(item.rect, item.depth))
            });
        }
    }

    struct VisGame;
    impl Game for VisGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Item>(w, |_, item, out| {
                if !item.declare {
                    return;
                }
                let look = BoxLook {
                    rect: item.rect,
                    depth: item.depth,
                    reject: item.reject,
                    drop_place: item.drop_place,
                };
                if item.use_instance {
                    out.instance(&item.key).look(look);
                } else {
                    out.look(look);
                }
            });
        }
        fn view(_: &Read, v: &mut ViewTick) {
            v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(10.0)));
        }
    }

    #[test]
    fn why_invisible_classifies_all_seeded_faults_and_instances() {
        let mut sim = Sim::new::<VisGame>((), 1, Identity::default()).unwrap();
        let mut ids = Vec::new();

        sim.edit(|w| {
            // 0: visible
            ids.push(w.spawn(Item {
                rect: [10.0, 10.0, 50.0, 50.0],
                depth: 0.5,
                reject: false,
                drop_place: false,
                use_instance: false,
                declare: true,
                key: 0,
            }));
            // 1: rejected by producer
            ids.push(w.spawn(Item {
                rect: [10.0, 10.0, 50.0, 50.0],
                depth: 0.5,
                reject: true,
                drop_place: false,
                use_instance: false,
                declare: true,
                key: 0,
            }));
            // 2: off-screen right
            ids.push(w.spawn(Item {
                rect: [900.0, 10.0, 950.0, 50.0],
                depth: 0.5,
                reject: false,
                drop_place: false,
                use_instance: false,
                declare: true,
                key: 0,
            }));
            // 3: zero extent
            ids.push(w.spawn(Item {
                rect: [100.0, 100.0, 100.0, 100.0],
                depth: 0.5,
                reject: false,
                drop_place: false,
                use_instance: false,
                declare: true,
                key: 0,
            }));
            // 4: occluder (nearer depth 0.8)
            ids.push(w.spawn(Item {
                rect: [200.0, 200.0, 300.0, 300.0],
                depth: 0.8,
                reject: false,
                drop_place: false,
                use_instance: false,
                declare: true,
                key: 0,
            }));
            // 5: occluded (farther depth 0.3)
            ids.push(w.spawn(Item {
                rect: [210.0, 210.0, 290.0, 290.0],
                depth: 0.3,
                reject: false,
                drop_place: false,
                use_instance: false,
                declare: true,
                key: 0,
            }));
            // 6: undeclared
            ids.push(w.spawn(Item {
                rect: [0.0; 4],
                depth: 0.5,
                reject: false,
                drop_place: false,
                use_instance: false,
                declare: false,
                key: 0,
            }));
            // 7: behind camera / dropped in place (must report AbsentFromReport, not NotDeclared)
            ids.push(w.spawn(Item {
                rect: [10.0, 10.0, 50.0, 50.0],
                depth: 0.5,
                reject: false,
                drop_place: true,
                use_instance: false,
                declare: true,
                key: 0,
            }));
            // 8: Owner::Instance (Plant Life PartOf pattern)
            ids.push(w.spawn(Item {
                rect: [400.0, 40.0, 460.0, 100.0],
                depth: 0.6,
                reject: false,
                drop_place: false,
                use_instance: true,
                declare: true,
                key: 42,
            }));
        });

        let mut renderer = Renderer::new(Default::default(), 0, 7);
        renderer.add(TestProducer::new());
        let mut view = View::new(
            ViewId(0),
            Size {
                width: 800.0,
                height: 600.0,
            },
            1.0,
        );
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        let report = renderer.report(&sim, &view, 0.0);

        assert!(matches!(
            why_invisible(&report, &LookTarget::Entity(ids[0])),
            VisibilityVerdict::Visible { .. }
        ));
        assert!(matches!(
            why_invisible(&report, &LookTarget::Entity(ids[1])),
            VisibilityVerdict::RejectedByProducer {
                reason: "missing material",
                ..
            }
        ));
        assert!(matches!(
            why_invisible(&report, &LookTarget::Entity(ids[2])),
            VisibilityVerdict::OffScreen {
                edges: ClipEdges { right: true, .. },
                ..
            }
        ));
        assert!(matches!(
            why_invisible(&report, &LookTarget::Entity(ids[3])),
            VisibilityVerdict::ZeroExtent { .. }
        ));
        assert!(matches!(
            why_invisible(&report, &LookTarget::Entity(ids[5])),
            VisibilityVerdict::LikelyOccluded {
                conservative: true,
                ..
            }
        ));
        assert_eq!(
            why_invisible(&report, &LookTarget::Entity(ids[6])),
            VisibilityVerdict::AbsentFromReport
        );
        assert_eq!(
            why_invisible(&report, &LookTarget::Entity(ids[7])),
            VisibilityVerdict::AbsentFromReport
        );

        let inst_seen = report
            .seen
            .iter()
            .find(|s| matches!(s.owner, Owner::Instance { .. }))
            .expect("instance owner present");
        let Owner::Instance { scope, key } = &inst_seen.owner else {
            unreachable!();
        };
        let target = LookTarget::instance(*scope, key.as_ref());
        assert!(matches!(
            why_invisible(&report, &target),
            VisibilityVerdict::Visible { .. }
        ));
    }
}
