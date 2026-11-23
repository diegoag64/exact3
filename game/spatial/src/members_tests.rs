use super::*;
fn growth(linear: bool) -> Result<(), String> {
    let mut set = Members::new(false);
    set.growth.linear = linear;
    let mut moved = 0;
    for i in 0..64_000 {
        let before = set.runs.first().map_or(0, |r| r.items.capacity());
        let item = Item {
            min: [0.0; 3],
            max: [0.0; 3],
            index: i,
            spread: false,
        };
        let (_, cost) = set.add(item, u32::MAX);
        moved += cost.growth;
        if before > 0 && set.runs[0].items.capacity() > before && cost.growth == 0 {
            return Err("growth is not counted".into());
        }
        let final_bytes = 64_000 * std::mem::size_of::<Item>() as u64;
        if moved > 2 * final_bytes {
            return Err("growth exceeds twice final size".into());
        }
        assert!(cost.compared <= 33);
    }
    assert!(moved > 0);
    eprintln!(
        "64,000 inserts: growth={moved} bytes, final={} bytes",
        set.len() * std::mem::size_of::<Item>()
    );
    let mut moved = 0;
    for _ in 0..64_000 {
        moved += set.take(0, u32::MAX, |_, _| {}).moved;
    }
    assert!(moved < 64_000 && set.len() == 0 && set.runs.is_empty());
    Ok(())
}
#[test]
fn set_growth_is_counted_and_amortized() {
    growth(false).unwrap();
}
#[test]
fn seeded_linear_growth_is_refused() {
    assert_eq!(growth(true).unwrap_err(), "growth exceeds twice final size");
}
