include!(concat!(env!("OUT_DIR"), "/case_folding.rs"));

pub fn canonical(ch: u32) -> u32 {
    let index = FOLD.partition_point(|&(_, end, _)| end < ch);
    if let Some(&(start, _, delta)) = FOLD.get(index).filter(|row| row.0 <= ch) {
        debug_assert!(start <= ch);
        ch.wrapping_add_signed(delta)
    } else {
        ch
    }
}

pub fn extra_ranges(start: u32, end: u32) -> impl Iterator<Item = (u32, u32)> {
    let left = FOLD.partition_point(|row| row.1 < start);
    let right = FOLD.partition_point(|row| row.0 <= end);
    FOLD[left..right].iter().map(move |&(a, b, delta)| {
        (
            a.max(start).wrapping_add_signed(delta),
            b.min(end).wrapping_add_signed(delta),
        )
    })
}

pub fn identifier(ch: u32, first: bool) -> bool {
    if matches!(ch, 36 | 95) || !first && matches!(ch, 0x200c | 0x200d) {
        return true;
    }
    let table = if first { ID_START } else { ID_CONTINUE };
    table
        .get(table.partition_point(|&(_, end)| end < ch))
        .is_some_and(|&(start, _)| start <= ch)
}

pub fn range_count() -> usize {
    FOLD.len()
}
