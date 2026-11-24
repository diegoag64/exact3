use super::*;
fn region(rows: RowSlots) -> Child {
    Child::Region(RegionInst {
        region: RegionsId(0),
        subject: None,
        active: Active::Rows {
            lookup: None,
            rows: vec![Row {
                allocated: [0; 2],
                key: Value::Number(1.),
                dup: 0,
                frame: Frame {
                    row: Some(rows.clone()),
                    ..Default::default()
                },
                slots: Some(rows),
                roots: vec![],
            }],
        },
    })
}
#[test]
fn candidate_cells_and_allocators_are_independent_until_replaced() {
    let live = Rc::new(RefCell::new(BTreeMap::from([(0, Value::Number(2.))])));
    let mut tree = Tree {
        has_collections: false,
        children: vec![region(live.clone())],
        last_roots: vec![],
        seen: Default::default(),
        last_work: Default::default(),
    };
    let copy = tree.candidate().unwrap();
    let Child::Region(r) = &copy.children[0] else {
        panic!()
    };
    let Active::Rows { rows, .. } = &r.active else {
        panic!()
    };
    let candidate = rows[0].slots.as_ref().unwrap();
    assert!(Rc::ptr_eq(candidate, rows[0].frame.row.as_ref().unwrap()));
    assert!(!Rc::ptr_eq(&live, candidate));
    candidate.borrow_mut().insert(0, Value::Number(3.));
    assert_eq!(live.borrow()[&0], Value::Number(2.));
    tree = copy;
    assert!(format!("{tree:?}").contains("Number(3.0)"));
    let ids = Ids::default();
    let mut next = ids.candidate();
    assert_eq!(next.fresh(), 1);
    assert_eq!(ids.next, 0);
}
