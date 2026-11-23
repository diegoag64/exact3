use super::*;
fn growth(linear: bool) -> Result<(), String> {
    let mut set = Members::new(false);
    set.growth.linear = linear;
    let mut moved = 0;
    for i in 0..64_000 {
        let before = set.nodes.capacity();
        let cost = set.edit(i, true);
        moved += cost.growth;
        if before > 0 && set.nodes.capacity() > before && cost.growth == 0 {
            return Err("growth is not counted".into());
        }
        let final_bytes = (2 * 64_000 - 1) * std::mem::size_of::<Node>() as u64;
        if moved > 2 * final_bytes {
            return Err("growth exceeds twice final size".into());
        }
        assert!(cost.compared <= 33);
    }
    assert!(moved > 0);
    eprintln!(
        "64,000 inserts: growth={moved} bytes, final={} bytes",
        set.nodes.len() * std::mem::size_of::<Node>()
    );
    let mut freed = 0;
    for i in 0..64_000 {
        freed += set.edit(i, false).growth;
    }
    assert!(freed > 0 && freed <= 2 * 128_000 * std::mem::size_of::<u32>() as u64);
    eprintln!("64,000 removals: free-list growth={freed} bytes");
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
