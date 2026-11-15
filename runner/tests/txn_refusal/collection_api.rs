refusal_fields!(CollectionFeedback {
    view,
    revision,
    scroll_sequence,
    offset,
    port_main,
    port_cross,
    cross,
    padding,
    measurements,
    focus_view,
    interaction_view
});
refusal_fields!(RowMeasurement { view, epoch, size });
refusal_fields!(AnchorCorrection {
    scroll_sequence,
    offset,
    from,
    smooth
});
