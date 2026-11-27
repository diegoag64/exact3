pub struct Table(&'static [u8]);

pub static PROPERTIES: Table = Table(include_bytes!(concat!(env!("OUT_DIR"), "/properties.bin")));

impl Table {
    pub fn ranges(&self, name: &[u8]) -> Option<impl ExactSizeIterator<Item = (u32, u32)>> {
        let word = |at| {
            self.0
                .get(at..at + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
        };
        let aliases = word(0)?;
        let set_count = word(4)?;
        let sets = 12 + 12 * aliases;
        let strings = sets + 8 * set_count;
        let data = strings + word(8)?;
        let mut left = 0;
        let mut right = aliases;
        while left < right {
            let mid = left + (right - left) / 2;
            let at = 12 + 12 * mid;
            let start = strings + word(at)?;
            let end = start + word(at + 4)?;
            match self.0.get(start..end)?.cmp(name) {
                std::cmp::Ordering::Less => left = mid + 1,
                std::cmp::Ordering::Greater => right = mid,
                std::cmp::Ordering::Equal => {
                    let set = sets + 8 * word(at + 8)?;
                    let from = data + word(set)?;
                    let to = from + 8 * word(set + 4)?;
                    let ranges = self.0.get(from..to)?;
                    return Some(ranges.chunks_exact(8).map(|pair| {
                        let lo = u32::from_le_bytes(pair[..4].try_into().unwrap());
                        let hi = u32::from_le_bytes(pair[4..].try_into().unwrap());
                        (lo, hi)
                    }));
                }
            }
        }
        None
    }
}
