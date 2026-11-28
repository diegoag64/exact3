use super::*;

const SIZES: [usize; 2] = [100, 10_000];

fn plan(n: usize) -> Vec<u8> {
    let mut source = super::super::wide_source(true);
    let reply = "  resource list = rows() as shape Row[] else empty()";
    let refresh = "mutation refreshed as shape Row queue refreshes list";
    for anchor in [reply, refresh] {
        assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
    }
    source = source
        .replace(
            reply,
            &format!(
                "  state list: Row[] = range({n}).map(i => Row(id=i + 1, title=`Note ${{i + 1}}`))"
            ),
        )
        .replace(refresh, "mutation refreshed as shape Row queue");
    contract::compile(&source).unwrap().encode()
}

fn read(counter: Counter, position: Position, seed: Seed) -> ([Costs; 2], Vec<String>) {
    let readings = SIZES.map(|n| cell(Fixture::State(&plan(n)), n, position, 1, counter, seed));
    let [small, large] = &readings;
    let label = format!("state {} 100 to 10000", position.name());
    let errors = PHASES
        .into_iter()
        .enumerate()
        .filter_map(|(i, phase)| compare(counter, phase, &small[i], &large[i], &label).err())
        .collect();
    (readings, errors)
}

pub(super) fn window_move(counter: Counter) -> Vec<String> {
    let ([_, large], mut errors) = read(counter, Position::First, Seed::None);
    errors.extend(read(counter, Position::Last, Seed::None).1);
    let n = SIZES[1];
    let bytes = plan(n);
    let moved = std::array::from_fn(|i| {
        if i == 0 {
            large.clone()
        } else {
            cell(
                Fixture::State(&bytes),
                n,
                Position::First,
                MOVES[i],
                counter,
                Seed::None,
            )
        }
    });
    let marginal = entered_law(counter, &moved);
    if matches!(counter, Counter::Instructions) {
        errors.extend(marginal);
        for (entered, costs) in MOVES.into_iter().zip(&moved) {
            let label = format!("state {entered} entered rows at {n}");
            errors.extend(work_ceiling(costs, &label).err());
            for (i, phase) in PHASES.into_iter().enumerate().skip(2) {
                errors.extend(compare(counter, phase, &large[i], &costs[i], &label).err());
            }
        }
    }
    errors
}

#[test]
#[ignore = "negative command: serializing the unchanged array must fail the input law"]
fn seeded_state_slot_serialization_fails_the_input_law() {
    let (_, errors) = read(Counter::for_host(), Position::First, Seed::UnchangedArray);
    assert!(
        errors
            .iter()
            .any(|error| error.starts_with("window input ")),
        "{errors:?}"
    );
}
