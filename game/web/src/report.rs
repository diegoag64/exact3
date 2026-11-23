use exact_game_core::data::OrderedMap;
use exact_game_render_core::LookReport;

fn summary(
    mut report: LookReport,
    sort: &mut exact_game_core::data::SortScratch,
) -> (LookReport, Vec<([u8; 4], u32, f32)>) {
    let [width, height] = report.pixels;
    let mut painted = vec![([0u8; 4], 0f32); (width * height) as usize];
    let mut perimeters = OrderedMap::<[u8; 4], f32>::new();
    exact_game_core::data::shared_sort_by_with(&mut report.seen, sort, |a, b| {
        (a.overlay, a.placed.layer).cmp(&(b.overlay, b.placed.layer))
    });
    for seen in &report.seen {
        let p = &seen.placed;
        let [left, top, right, bottom] = p.rect;
        if perimeters.get(&p.tint).is_none() {
            perimeters.insert(p.tint, 0.0);
        }
        *perimeters.get_mut(&p.tint).expect("the tint just inserted") +=
            2. * ((right - left).abs() + (bottom - top).abs());
        let x0 = (left - 0.5).ceil().max(0.) as u32;
        let x1 = (right - 0.5).ceil().max(0.).min(width as f32) as u32;
        let y0 = (top - 0.5).ceil().max(0.) as u32;
        let y1 = (bottom - 0.5).ceil().max(0.).min(height as f32) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = &mut painted[(y * width + x) as usize];
                if p.depth >= pixel.1 {
                    *pixel = (p.tint, p.depth);
                }
            }
        }
    }
    let mut counts = OrderedMap::<[u8; 4], u32>::new();
    for (rgba, _) in painted {
        if counts.get(&rgba).is_none() {
            counts.insert(rgba, 0);
        }
        *counts.get_mut(&rgba).expect("the colour just inserted") += 1;
    }
    let colours = perimeters
        .iter()
        .map(|(rgba, perimeter)| (*rgba, *counts.get(rgba).unwrap_or(&0), *perimeter))
        .collect();
    (report, colours)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[rustfmt::skip]
pub(crate) fn bytes(report: LookReport, sort: &mut exact_game_core::data::SortScratch) -> Vec<u8> {
    let (report, colours) = summary(report, sort);
    let rectangles: Vec<_> = report.seen.iter().map(|seen| format!("{:?}", seen.placed.rect)).collect();
    let colours: Vec<_> = colours.iter().map(|(rgba, pixels, perimeter)| format!("{{\"rgba\":{rgba:?},\"pixels\":{pixels},\"perimeter\":{perimeter}}}")).collect();
    let json = format!(
        "{{\"tick\":{},\"phase\":{},\"pixels\":{:?},\"rectangles\":[{}],\"colours\":[{}]}}",
        report.tick.0, report.phase, report.pixels, rectangles.join(","), colours.join(",")
    );
    let mut out = Vec::with_capacity(json.len() + 1); out.push(0); out.extend(json.bytes()); out
}

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[rustfmt::skip]
pub(crate) fn bytes(report: LookReport, sort: &mut exact_game_core::data::SortScratch) -> Vec<u8> {
    fn u32(out: &mut Vec<u8>, value: u32) { out.extend(value.to_le_bytes()); }
    fn f32(out: &mut Vec<u8>, value: f32) { u32(out, value.to_bits()); }
    let (report, colours) = summary(report, sort);
    let mut out = vec![1];
    u32(&mut out, report.pixels[0]); u32(&mut out, report.pixels[1]);
    out.extend(report.tick.0.to_le_bytes()); f32(&mut out, report.phase);
    u32(&mut out, report.seen.len() as u32);
    for seen in report.seen { for value in seen.placed.rect { f32(&mut out, value); } }
    u32(&mut out, colours.len() as u32);
    for (rgba, pixels, perimeter) in colours { out.extend(rgba); u32(&mut out, pixels); f32(&mut out, perimeter); }
    out
}
