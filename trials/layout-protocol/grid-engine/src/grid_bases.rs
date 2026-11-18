{
    // A max-track estimate or a base size still under revision is available
    // space for a probe. Only an independently fixed span is a percent basis.
    let fixed_entries = |tracks: &[GridTrack], basis| {
        tracks.iter().map(|track| {
            let calc = |handle, basis| tree.calc(handle, basis);
            let min = track.min_track_sizing_function.definite_value(basis, calc)?;
            let max = track.max_track_sizing_function.definite_value(basis, calc)?;
            (min == max).then_some(min)
        }).collect::<Vec<_>>()
    };
    let fixed_columns = fixed_entries(&columns, inner_node_size.width);
    let fixed_rows = fixed_entries(&rows, inner_node_size.height);
    let mut records = fixed_columns.len() + fixed_rows.len();
    let mut spans = 0;
    let total = |values: &[Option<f32>]| {
        values.iter().fold(Some(0.0), |sum, &value| Some(sum? + value?))
    };
    for item in &items {
        let inline = &fixed_columns[item.track_range_excluding_lines(AbstractAxis::Inline)];
        let block = &fixed_rows[item.track_range_excluding_lines(AbstractAxis::Block)];
        records += inline.len() + block.len();
        spans += usize::from(item.span(AbstractAxis::Inline)) + usize::from(item.span(AbstractAxis::Block));
        tree.grid_item_bases(item.node, Size {
            width: total(inline),
            height: total(block),
        });
    }
    tree.grid_basis_records(records, spans);
}
