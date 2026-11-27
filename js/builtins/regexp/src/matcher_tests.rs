use super::*;
use crate::{pattern, program};
use std::time::Instant;

struct Count(usize, Vec<u16>);
impl Budget for Count {
    fn unit(&self, index: usize) -> Option<u16> {
        self.1.get(index).copied()
    }
    fn spend(&mut self, n: usize) -> Result<(), Failure> {
        self.0 += n;
        Ok(())
    }
    fn memory(&mut self, _: usize) -> Result<(), Failure> {
        Ok(())
    }
}

fn measured(pattern: &str, n: usize, flags: u8, table: Option<&crate::properties::Table>) -> usize {
    let units: Vec<_> = pattern.encode_utf16().collect();
    let code = program::compile(
        pattern::parse(&units, flags).unwrap(),
        flags,
        table,
        &mut Count(0, Vec::new()),
    )
    .unwrap();
    let now = Instant::now();
    let mut count = Count(0, vec![97; n]);
    let matched = find(&code, flags, n, 0, &mut count).unwrap().unwrap();
    assert_eq!(matched.whole, 0..n);
    println!("{pattern} n={n} work={} time={:?}", count.0, now.elapsed());
    count.0
}

#[test]
fn seeded_redundant_assertion_exceeds_linear_match_bound() {
    for n in [16, 128] {
        let bound = 6 * n + 16;
        assert!(measured("^a+$", n, 0, None) <= bound);
        assert!(measured("^(?:a(?=))+$", n, 0, None) > bound);
    }
}

#[test]
fn seeded_property_assertion_exceeds_linear_match_bound() {
    let table = Some(&crate::properties::PROPERTIES);
    for n in [16, 128] {
        let bound = 8 * n + 16;
        assert!(measured(r"^\p{ASCII}+$", n, UNICODE | STICKY, table) <= bound);
        assert!(measured(r"^(?:\p{ASCII}(?=))+$", n, UNICODE | STICKY, table) > bound);
    }
}
