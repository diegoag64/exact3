pub(super) fn draw<'a>(
    mut stations: impl ExactSizeIterator<Item = &'a str>,
    selected: &str,
    mut departures: impl Iterator<Item = f64>,
    now: f64,
    em: f64,
    [w, h]: [f64; 2],
    mut rectangle: impl FnMut([f64; 4], u32, bool),
) {
    rectangle([0.0, 0.0, w, h], 0, false);
    let n = stations.len();
    if n == 0 {
        return;
    }
    let k = em / 16.0;
    let x = 0.5 * w;
    let (top, bottom) = (16.0 + 0.625 * em, h - 16.0 - 0.625 * em);
    let y_of = |i: usize| top + (bottom - top) * (i as f64 / (n.max(2) - 1) as f64);
    rectangle([x - 1.5 * k, top, 3.0 * k, bottom - top], 0xbfbfbfff, true);
    if let (Some(sel), Some(at)) = (
        stations.position(|id| id == selected),
        departures.find(|&at| at >= now),
    ) {
        let progress = 1.0 - (((at - now) / 60_000.0).max(0.0) / 20.0).min(1.0);
        let from = (sel + 1).min(n - 1);
        let y = y_of(from) + (y_of(sel) - y_of(from)) * progress;
        rectangle(
            [x - 23.0 * k, y - 5.0 * k, 10.0 * k, 10.0 * k],
            0x2980e6ff,
            true,
        );
    }
}
