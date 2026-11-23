#[cfg(debug_assertions)]
use super::Geometry;
#[cfg(debug_assertions)]
use exact_game_core::data::IndexFault;
#[cfg(debug_assertions)]
use exact_gpu_device::VertexFormat;

#[cfg(debug_assertions)]
fn reaches_descending_law(fault: IndexFault) -> Result<Vec<(u32, u64, u64)>, String> {
    let mut readings = Vec::new();
    for n in [1_024u32, 8_192] {
        let indices: Vec<u32> = (0..3 * n).collect();
        let vertices = vec![0u8; (3 * n as usize) * 8];
        let geometry = Geometry::new(
            "reaches-law",
            &[VertexFormat::Float32x2],
            vertices,
            Some(indices),
        );
        geometry.reaches.borrow_mut().set_fault(fault);
        for i in (0..n).rev() {
            let first = 3 * i;
            let got = geometry.reach(first, 3);
            let expected = (first, first + 2);
            if got != expected {
                return Err(format!("N = {n}, i = {i}: reach {got:?} != {expected:?}"));
            }
        }
        let reaches = geometry.reaches.borrow();
        let (comparisons, moves) = (reaches.comparisons(), reaches.moves());
        let work = comparisons + moves;
        let n_log_n = n as u64 * n.ilog2() as u64;
        // Predeclared bounds (W10): 2 descents per distinct insert (~2.9 N log2 N comparisons),
        // O(N) moves (< 1 N log2 N); total work <= 6 N log2 N, moves <= 2 N log2 N.
        let max_comparisons = 4 * n_log_n;
        let max_moves = 2 * n_log_n;
        let max_work = 6 * n_log_n;
        if comparisons > max_comparisons {
            return Err(format!(
                "N = {n}: {comparisons} comparisons exceed {max_comparisons} (4 * N log2 N)"
            ));
        }
        if moves > max_moves {
            return Err(format!(
                "N = {n}: {moves} moves exceed {max_moves} (2 * N log2 N)"
            ));
        }
        if work > max_work {
            return Err(format!(
                "N = {n}: total work {work} ({comparisons} cmp + {moves} moves) exceeds {max_work} (6 * N log2 N)"
            ));
        }
        readings.push((n, comparisons, moves));
    }
    Ok(readings)
}

#[cfg(debug_assertions)]
#[test]
fn geometry_reaches_descending_inserts_stay_within_n_log_n_at_1024_and_8192() {
    let readings = reaches_descending_law(IndexFault::None).unwrap();
    for (n, cmp, moves) in &readings {
        println!(
            "geometry.reaches N={n}: comparisons={cmp} moves={moves} work={}",
            cmp + moves
        );
    }
    assert_eq!(readings.len(), 2);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sorted_vector_geometry_reaches_is_refused() {
    let error = reaches_descending_law(IndexFault::SortedVec).unwrap_err();
    println!("geometry.reaches seed refusal: {error}");
    assert!(error.contains("moves exceed"), "{error}");
}
