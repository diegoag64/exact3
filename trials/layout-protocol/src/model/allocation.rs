use super::{geometry::*, *};
use num_rational::BigRational;

pub(super) fn sum(
    node: &Node,
    values: impl IntoIterator<Item = Length>,
) -> Result<Length, Diagnostic> {
    values
        .into_iter()
        .try_fold(0, |total, n| add(node, total, n))
}

pub(super) fn allocate(
    node: &Node,
    triples: &[Triple],
    grow: &[Ratio],
    target: Length,
) -> Result<Vec<Length>, Diagnostic> {
    let minimum = sum(node, triples.iter().map(|x| x.minimum))?;
    let ideal = sum(node, triples.iter().map(|x| x.ideal))?;
    if target < minimum {
        return Ok(triples.iter().map(|x| x.minimum).collect());
    }
    if target == ideal {
        return Ok(triples.iter().map(|x| x.ideal).collect());
    }

    let growing = target > ideal;
    let participants: Vec<_> = triples
        .iter()
        .zip(grow)
        .map(|(sizes, grow)| {
            let (capacity, weight) = if growing {
                (
                    sizes.maximum.map(|max| max - sizes.ideal),
                    BigRational::new(grow.numerator.into(), grow.denominator.into()),
                )
            } else {
                (Some(sizes.ideal - sizes.minimum), rational(sizes.ideal))
            };
            (capacity, weight)
        })
        .collect();
    let zero = rational(0);
    let mut thresholds = Vec::new();
    let mut weight_sum = zero.clone();
    for (index, (capacity, weight)) in participants.iter().enumerate() {
        if weight == &zero {
            continue;
        }
        weight_sum += weight;
        if let Some(capacity) = capacity {
            thresholds.push((rational(*capacity) / weight, index));
        }
    }
    thresholds.sort_unstable();

    // Remove each saturated participant once, then share what remains at one rate.
    let mut remaining = target.abs_diff(ideal) as Length;
    for (threshold, index) in thresholds {
        if rational(remaining) / &weight_sum <= threshold {
            break;
        }
        let (capacity, weight) = &participants[index];
        remaining -= capacity.unwrap();
        weight_sum -= weight;
    }
    let (lambda, unused) = if weight_sum == zero {
        (zero, remaining)
    } else {
        (rational(remaining) / weight_sum, 0)
    };

    // Floors apply to final sizes on both growth and shrink. Remainders follow source order.
    let mut floored = Vec::with_capacity(triples.len());
    let mut floor_sum = 0;
    for (sizes, (capacity, weight)) in triples.iter().zip(participants) {
        let share = &lambda * weight;
        let share = match capacity {
            Some(cap) => share.min(rational(cap)),
            None => share,
        };
        let exact = if growing {
            rational(sizes.ideal) + share
        } else {
            rational(sizes.ideal) - share
        };
        let floor = Length::try_from(exact.to_integer()).map_err(|_| {
            Diagnostic::at(
                node,
                "length-overflow",
                "reduce sizes participating in the allocation",
            )
        })?;
        floor_sum = add(node, floor_sum, floor)?;
        floored.push((floor, !exact.is_integer()));
    }
    let mut remainder = if growing {
        target - unused - floor_sum
    } else {
        target - floor_sum
    };
    Ok(floored
        .into_iter()
        .map(|(floor, fractional)| {
            if fractional && remainder > 0 {
                remainder -= 1;
                floor + 1
            } else {
                floor
            }
        })
        .collect())
}

fn rational(value: Length) -> BigRational {
    BigRational::from_integer(value.into())
}
