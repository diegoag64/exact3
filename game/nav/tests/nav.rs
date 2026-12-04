use exact_game_core::data;
use exact_game_nav::{
    find_path, verify_reach, Bounds, ClaimVerdict, Connectivity, DistanceField, NavCell,
    PathResult, ReachClaim, TileDomain,
};
use exact_game_tiles::{Cell as TileCell, Layer, ONE_WAY, SOLID};

fn solid_tile() -> TileCell {
    TileCell {
        tile: 1,
        flags: SOLID,
    }
}

fn one_way_tile() -> TileCell {
    TileCell {
        tile: 2,
        flags: ONE_WAY,
    }
}

#[test]
fn deterministic_paths_octile_and_directed_ledges() {
    // 8-way no-corner-cutting check: diagonal wall across (1,0) and (0,1) must block (0,0)->(1,1).
    let mut layer = Layer::default();
    layer.set([1, 0], solid_tile());
    layer.set([0, 1], solid_tile());
    let dom = TileDomain::solid_only(
        &layer,
        Bounds::new(0, 0, 4, 4),
        Connectivity::EightNoCornerCut,
    );
    assert!(matches!(
        find_path(&dom, NavCell::new(0, 0), NavCell::new(1, 1), 100),
        PathResult::Closed { .. }
    ));

    // Open diagonal step succeeds with exact octile cost 14.
    let empty = Layer::default();
    let open = TileDomain::solid_only(
        &empty,
        Bounds::new(0, 0, 8, 8),
        Connectivity::EightNoCornerCut,
    );
    let PathResult::Found { cells, cost, .. } =
        find_path(&open, NavCell::new(0, 0), NavCell::new(3, 2), 200)
    else {
        panic!("expected path");
    };
    assert_eq!(cost, 14 * 2 + 10);
    assert_eq!(cells.first().copied(), Some(NavCell::new(0, 0)));
    assert_eq!(cells.last().copied(), Some(NavCell::new(3, 2)));

    // Directed ONE_WAY ledge: moving upward (dy == +1) through ONE_WAY allowed, downward blocked.
    let mut tower = Layer::default();
    for x in 0..4 {
        tower.set([x, 2], one_way_tile());
    }
    let ledge = TileDomain::with_edge_cost(
        &tower,
        Bounds::new(0, 0, 4, 5),
        Connectivity::Four,
        1,
        |from, ft, to, tt| {
            if (tt.flags & SOLID) != 0 {
                return None;
            }
            if from.y > to.y && ft.flags & ONE_WAY != 0 {
                return None; // cannot drop downward through one-way platform
            }
            Some(1)
        },
    );
    assert!(matches!(
        find_path(&ledge, NavCell::new(1, 0), NavCell::new(1, 4), 100),
        PathResult::Found { .. }
    ));
    assert!(matches!(
        find_path(&ledge, NavCell::new(1, 4), NavCell::new(1, 0), 100),
        PathResult::Closed { .. }
    ));
}

#[test]
fn incremental_distance_field_repair_and_mid_repair_save() {
    let bounds = Bounds::new(0, 0, 16, 16);
    let mut layer = Layer::default();
    let goal = NavCell::new(14, 7);
    let mut field = DistanceField::new(goal, bounds);
    let dom = TileDomain::solid_only(&layer, bounds, Connectivity::Four);
    let initial_spent = field.advance(&dom, 10_000);
    assert!(field.is_settled());
    assert_eq!(initial_spent, 256);
    assert_eq!(field.distance(NavCell::new(0, 7)), Some(140));

    // Place a single wall at (13, 7) directly west of goal; repair incrementally across small tick budgets
    // AND serialize/deserialize mid-repair to prove bit-identical resumption!
    layer.set([13, 7], solid_tile());
    field.on_cell_blocked(NavCell::new(13, 7));

    let dom_blocked = TileDomain::solid_only(&layer, bounds, Connectivity::Four);
    let mut branch_a = field.clone();
    let mut total_visits = 0u32;
    // Step 1: tiny partial budget mid-repair.
    total_visits += branch_a.advance(&dom_blocked, 5);
    assert!(
        !branch_a.is_settled(),
        "must still be mid-repair after budget=5"
    );

    // Save & load mid-repair via exact_game_data canonical codec!
    let saved_bytes = data::encode(&branch_a);
    let mut branch_b: DistanceField = data::decode(&saved_bytes).expect("decode mid-repair field");

    while !branch_a.is_settled() {
        total_visits += branch_a.advance(&dom_blocked, 8);
    }
    while !branch_b.is_settled() {
        branch_b.advance(&dom_blocked, 8);
    }
    assert!(
        branch_a == branch_b,
        "mid-repair save/load must converge bit-identically"
    );
    // Blocking one cell must NOT reopen the whole 16x16=256-cell grid!
    assert!(
        total_visits < 120,
        "localized repair visited too many cells: {total_visits}"
    );
    assert_eq!(branch_a.distance(NavCell::new(13, 7)), None);
    // Shortest detour around (13,7) from (12,7) to (14,7) is 4 ortho steps = 40.
    assert_eq!(branch_a.distance(NavCell::new(12, 7)), Some(40));
    let step = branch_a.toward(&dom_blocked, NavCell::new(12, 7)).unwrap();
    assert!(step == NavCell::new(12, 6) || step == NavCell::new(12, 8));

    // Re-open (13, 7) and verify distance returns to 20 locally.
    layer.set([13, 7], TileCell::default());
    let dom_open = TileDomain::solid_only(&layer, bounds, Connectivity::Four);
    branch_a.on_cell_opened(&dom_open, NavCell::new(13, 7));
    let open_visits = branch_a.advance(&dom_open, 1000);
    assert!(open_visits < 60, "opening repair visited {open_visits}");
    assert_eq!(branch_a.distance(NavCell::new(12, 7)), Some(20));
}

#[test]
fn seeded_spent_is_closed_unbounded_and_model_trusted_refused() {
    let bounds = Bounds::new(0, 0, 8, 8);
    let mut layer = Layer::default();
    let dom = TileDomain::solid_only(&layer, bounds, Connectivity::Four);

    // 1. Spent vs Closed distinction.
    let spent = find_path(&dom, NavCell::new(0, 0), NavCell::new(7, 7), 3);
    assert!(matches!(spent, PathResult::Spent { expanded: 3 }));

    // 2. Reachability Witnessed, ModelMismatch (never trusting a wrong model), and Refuted cut cells.
    let claim = ReachClaim {
        from: NavCell::new(0, 0),
        to: NavCell::new(3, 0),
        budget: 100,
    };
    assert!(matches!(
        verify_reach(&dom, claim, |_| Ok(())),
        ClaimVerdict::Witnessed { cost: 30, .. }
    ));
    let mismatch = verify_reach(&dom, claim, |_| Err((2, NavCell::new(1, 0))));
    assert_eq!(
        mismatch,
        ClaimVerdict::ModelMismatch {
            planned_step: 2,
            expected: NavCell::new(2, 0),
            actual: NavCell::new(1, 0),
        }
    );

    // Wall off x == 2 across the entire tower -> Refuted with canonical cut cells along x == 2.
    for y in 0..8 {
        layer.set([2, y], solid_tile());
    }
    let blocked = TileDomain::solid_only(&layer, bounds, Connectivity::Four);
    let ClaimVerdict::Refuted { cut_cells } = verify_reach(&blocked, claim, |_| Ok(())) else {
        panic!("expected Refuted");
    };
    assert_eq!(cut_cells.len(), 8);
    assert_eq!(cut_cells[0], NavCell::new(2, 0));
    assert_eq!(cut_cells[7], NavCell::new(2, 7));

    // 3. Field never expands outside its declared Bounds.
    let small = Bounds::new(2, 2, 4, 4);
    let mut f = DistanceField::new(NavCell::new(2, 2), small);
    let empty_big = Layer::default();
    let dom_big = TileDomain::solid_only(&empty_big, Bounds::new(0, 0, 8, 8), Connectivity::Four);
    f.advance(&dom_big, 500);
    assert_eq!(f.distance(NavCell::new(1, 2)), None);
    assert_eq!(f.distance(NavCell::new(4, 2)), None);
    assert_eq!(f.distance(NavCell::new(3, 3)), Some(20));
}
