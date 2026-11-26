use super::*;
fn accepts(n: usize, scan: bool) -> bool {
    let fields: Vec<_> = (0..n)
        .map(|tag| crate::Field {
            tag: tag as u32,
            name: "",
            shape: Shape::U8,
            default: None,
        })
        .collect();
    let mut report = LoadReport::default();
    let work = if scan {
        fields
            .iter()
            .map(|f| report.field_counted(1, f.tag, false, false, true))
            .sum()
    } else {
        report.removed_fields(1, &fields)
    };
    assert_eq!(report.fields.len(), n);
    assert!(report
        .fields
        .iter()
        .all(|f| f.removed == 1 && f.changed == 0));
    eprintln!("dropped fields {n}: {work} comparisons/entries");
    work <= 8 * n as u64 * (n.ilog2() as u64 + 1)
}
#[test]
fn dropped_field_reporting_is_bounded() {
    for n in [256, 2048] {
        assert!(accepts(n, false));
    }
}
#[test]
fn seeded_counterpart_scans_exceed_the_bound() {
    for n in [256, 2048] {
        assert!(!accepts(n, true));
    }
}
