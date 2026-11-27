use std::fmt;

/// A principal box: its border box in sixty-fourths of a CSS pixel relative
/// to the page, and its scrolling area's width and height in the whole CSS
/// pixels the browser reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub rect: [i32; 4],
    pub scroll: [i32; 2],
}

pub type Frames = Vec<Option<Frame>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    pub node: usize,
    pub edge: &'static str,
    pub expected: Option<i32>,
    pub actual: Option<i32>,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn value(n: Option<i32>) -> String {
            n.map_or_else(|| "-".into(), |n| n.to_string())
        }
        write!(
            f,
            "{} {} {} {}",
            self.node,
            self.edge,
            value(self.expected),
            value(self.actual)
        )
    }
}

pub fn compare(expected: &Frames, actual: &Frames) -> Option<Difference> {
    compare_with(expected, actual, || {})
}

fn compare_with(
    expected: &Frames,
    actual: &Frames,
    mut observe_comparison: impl FnMut(),
) -> Option<Difference> {
    assert_eq!(
        expected.len(),
        actual.len(),
        "different authored box counts"
    );
    let mut change = |node, edge, expected, actual| {
        observe_comparison();
        (expected != actual).then_some(Difference {
            node,
            edge,
            expected,
            actual,
        })
    };
    for (node, (expected, actual)) in expected.iter().zip(actual).enumerate() {
        match (expected, actual) {
            (Some(expected), Some(actual)) => {
                for (i, edge) in ["x", "y", "width", "height"].into_iter().enumerate() {
                    if let Some(d) =
                        change(node, edge, Some(expected.rect[i]), Some(actual.rect[i]))
                    {
                        return Some(d);
                    }
                }
            }
            _ => {
                if let Some(d) = change(node, "box", expected.map(|_| 1), actual.map(|_| 1)) {
                    return Some(d);
                }
            }
        }
    }
    for (node, (expected, actual)) in expected.iter().zip(actual).enumerate() {
        for (i, edge) in ["scroll-width", "scroll-height"].into_iter().enumerate() {
            let extent = |frame: &Option<Frame>| frame.map(|f| f.scroll[i]);
            if let Some(d) = change(node, edge, extent(expected), extent(actual)) {
                return Some(d);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_work_law_refuses_a_second_comparison_per_edge() {
        use std::time::Instant;

        fn bound(boxes: usize, comparisons: usize) -> Result<(), usize> {
            if comparisons <= 6 * boxes {
                Ok(())
            } else {
                Err(comparisons)
            }
        }
        for boxes in [8, 64] {
            let rows = vec![
                Some(Frame {
                    rect: [0, 0, 128, 128],
                    scroll: [2, 2]
                });
                boxes
            ];
            let start = Instant::now();
            let mut comparisons = 0;
            assert_eq!(compare_with(&rows, &rows, || comparisons += 1), None);
            let elapsed = start.elapsed();
            assert_eq!(comparisons, 6 * boxes);
            assert_eq!(bound(boxes, comparisons), Ok(()));
            let mut repeated = 0;
            for _ in 0..2 {
                assert_eq!(compare_with(&rows, &rows, || repeated += 1), None);
            }
            assert_eq!(bound(boxes, repeated), Err(12 * boxes));
            println!("{boxes} boxes: {comparisons} comparisons in {elapsed:?}; seed {repeated}");
        }
    }

    #[test]
    fn seeded_geometry_reports_the_first_changed_dimension() {
        let frame = |rect, scroll| Some(Frame { rect, scroll });
        let reference = vec![
            frame([0, 0, 640, 384], [10, 6]),
            frame([64, 128, 64, 64], [1, 1]),
            frame([320, 64, 128, 128], [2, 2]),
            None,
        ];
        assert_eq!(compare(&reference, &reference), None);
        let mut wide = reference.clone();
        wide[1].as_mut().unwrap().rect[2] += 1;
        let mut swapped = reference.clone();
        swapped.swap(1, 2);
        let mut origin = reference.clone();
        origin[1].as_mut().unwrap().rect[1] -= 64;
        let mut extent = reference.clone();
        extent[0].as_mut().unwrap().scroll[1] += 1;
        let mut presence = reference.clone();
        presence[3] = frame([0; 4], [0, 0]);
        for (actual, node, edge, expected, changed) in [
            (wide, 1, "width", Some(64), Some(65)),
            (swapped, 1, "x", Some(64), Some(320)),
            (origin, 1, "y", Some(128), Some(64)),
            (extent, 0, "scroll-height", Some(6), Some(7)),
            (presence, 3, "box", None, Some(1)),
        ] {
            assert_eq!(
                compare(&reference, &actual),
                Some(Difference {
                    node,
                    edge,
                    expected,
                    actual: changed
                }),
                "seed for {edge}"
            );
        }
    }
}
