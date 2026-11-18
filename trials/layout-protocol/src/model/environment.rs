use super::{Axis, Direction, Edges, Length, Ratio};
use exact_kernel::style::{Edge, Env, Region};

/// Resolve only the authored edges for this wrapper from the host's region.
/// The fixture format has already selected an environment for the subtree.
pub fn inset_edges(
    values: [Result<Length, (Axis, bool)>; 4],
    env: &Env,
    region: Option<Region>,
    direction: Direction,
    quantum: Ratio,
) -> Option<Edges> {
    let inset = |edge| region.map_or_else(|| env.inset(edge), |r| env.region_inset(r, edge));
    let mut resolved = [0; 4];
    for (slot, value) in resolved.iter_mut().zip(values) {
        *slot = match value {
            Ok(ticks) => ticks,
            Err((axis, end)) => {
                let edge = match axis {
                    Axis::Inline if end == (direction == Direction::Rtl) => Edge::Left,
                    Axis::Inline => Edge::Right,
                    Axis::Block if end => Edge::Bottom,
                    Axis::Block => Edge::Top,
                };
                let ticks =
                    f64::from(inset(edge)) * quantum.denominator as f64 / quantum.numerator as f64;
                if quantum.numerator <= 0
                    || quantum.denominator <= 0
                    || !ticks.is_finite()
                    || ticks < 0.0
                    || ticks >= Length::MAX as f64
                {
                    return None;
                }
                ticks.ceil() as Length
            }
        };
    }
    let [inline_start, block_start, inline_end, block_end] = resolved;
    Some(Edges {
        start: [inline_start, block_start],
        end: [inline_end, block_end],
    })
}
