//! Layout and placement (LLP 1183.006 B4). Each picture is laid out for its
//! sampling, in its own record. A picture sampled linearly has colour copied
//! into each fully transparent texel beside an opaque one, within its
//! rectangle; unless it is its producer's own texture, each of its rectangles
//! is copied into a slot of its own, bled there and given a replicated border,
//! so neither a neighbouring picture, a neighbouring frame nor an overlapping
//! rectangle bleeds into it. A layout's size is computed, and compared with a
//! layer, before a pixel of it is held. Then each picture is placed: a layer of
//! its group and an origin, in its sampling's array; groups share no layer.

use crate::png::Image;
use crate::settings::Settings;
use crate::{Fault, Seed, Seeds};
use exact_game_asset::record::{self, Rect, Sampling};

/// The border around each rectangle of a linear picture.
pub const BORDER: u32 = 1;

/// A picture laid out: its record's size, sampling, border and cut (a grid, or
/// named rectangles in record pixels), and its pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    pub size: [u32; 2],
    pub sampling: Sampling,
    pub border: u32,
    pub grid: Option<[u32; 2]>,
    pub rects: Vec<Rect>,
    pub pixels: Vec<u8>,
}

/// A picture's layout before a pixel of it is held: its record's size, border
/// and cut, and where each rectangle's slot is.
#[derive(Clone, Debug)]
pub struct Plan {
    pub size: [u32; 2],
    pub sampling: Sampling,
    pub border: u32,
    pub grid: Option<[u32; 2]>,
    /// The file's width and height.
    file: [u32; 2],
    /// Each named rectangle in its file's pixels, and its slot's corner in the
    /// sheet (zero for a picture kept as its file is).
    named: Vec<(Rect, [u32; 2])>,
}

fn settings_fault(why: String) -> Fault {
    Fault::new("A-layout", why, "change its settings beside it (`.import`)")
}

/// The rectangles a picture's settings cut it into, in its file's pixels: a
/// grid's columns and rows, or the named rectangles.
fn cut(size: [u32; 2], s: &Settings) -> Result<Result<[u32; 2], Vec<Rect>>, String> {
    let [w, h] = size;
    if !s.rects.is_empty() {
        if s.grid.is_some() || s.whole.is_some() {
            return Err("is cut both by `rect` and by `grid` or `tiles`/`glyphs`; keep one".into());
        }
        let mut rects = Vec::new();
        for (name, [x, y, rw, rh], pivot) in &s.rects {
            let inside =
                |a: u32, n: u32, of: u32| n > 0 && u64::from(a) + u64::from(n) <= u64::from(of);
            if !inside(*x, *rw, w) || !inside(*y, *rh, h) {
                return Err(format!(
                    "has `rect \"{name}\"` outside its {w} by {h} pixels, or empty"
                ));
            }
            let name = exact_game_core::data::fnv1a(name.as_bytes());
            let pivot = *pivot;
            rects.push(Rect {
                name,
                x: *x,
                y: *y,
                w: *rw,
                h: *rh,
                pivot,
            });
        }
        // Named rectangles are kept in one order whatever order they are
        // written in, so the record's bytes do not depend on it.
        rects.sort_unstable();
        return Ok(Err(rects));
    }
    let [cols, rows] = s.grid.unwrap_or([1, 1]);
    if cols == 0 || rows == 0 || !w.is_multiple_of(cols) || !h.is_multiple_of(rows) {
        return Err(format!(
            "is {w} by {h} pixels, which `grid {cols} {rows}` does not divide"
        ));
    }
    Ok(Ok([cols, rows]))
}

/// Plans the layout of a picture of `size` for `sampling` in a layer of
/// `layer` pixels, in checked arithmetic: refused, naming the layer, where it
/// is larger than a layer, before anything the size of the picture is held.
/// Named rectangles of a linear picture are set apart in shelves no wider than
/// `layer`.
pub fn plan(
    size: [u32; 2],
    s: &Settings,
    sampling: Sampling,
    layer: u32,
    seeds: Seeds,
) -> Result<Plan, Fault> {
    let cut = cut(size, s).map_err(settings_fault)?;
    let bordered = sampling == Sampling::Linear && s.whole.is_none() && !seeds.has(Seed::NoBorder);
    let b = u64::from(BORDER) * u64::from(bordered);
    let pad = |n: u32| u64::from(n) + 2 * b;
    let [w, h] = size.map(u64::from);
    let (extent, slots) = match &cut {
        _ if !bordered => ([w, h], Vec::new()),
        Ok([cols, rows]) => {
            let [cols, rows] = [*cols, *rows].map(u64::from);
            (
                [pad((w / cols) as u32) * cols, pad((h / rows) as u32) * rows],
                Vec::new(),
            )
        }
        Err(rects) if seeds.has(Seed::BorderAroundFile) => {
            let corners = rects.iter().map(|r| [u64::from(r.x), u64::from(r.y)]);
            ([pad(size[0]), pad(size[1])], corners.collect())
        }
        Err(rects) => shelves(rects.iter().map(|r| [pad(r.w), pad(r.h)]), layer.into()),
    };
    let [ew, eh] = extent;
    if seeds.has(Seed::RefusedAfterHeld) {
        let bytes = ew.saturating_mul(eh).saturating_mul(4);
        let _ = Vec::<u8>::new().try_reserve_exact(usize::try_from(bytes).unwrap_or(usize::MAX));
    }
    let over = |n: u64| n > u64::from(layer);
    if s.whole.is_none() && (over(ew) || over(eh)) && !seeds.has(Seed::LayerUnchecked) {
        let message = format!("is {ew} by {eh} pixels laid out, larger than a layer of {layer} (the manifest's `layer {layer}`)");
        let fix = "cut the picture smaller, or write a larger `layer` in the manifest";
        return Err(Fault::new("A-layout", message, fix));
    }
    let (Ok(width), Ok(height)) = (u32::try_from(ew), u32::try_from(eh)) else {
        return Err(settings_fault(format!(
            "is {ew} by {eh} pixels laid out, more than a picture may be"
        )));
    };
    let grid = cut.as_ref().ok().copied();
    let named = match cut {
        Ok(_) => Vec::new(),
        Err(rects) => {
            let slots = slots.into_iter().map(|s| s.map(|v| v as u32));
            rects
                .into_iter()
                .zip(slots.chain(std::iter::repeat([0, 0])))
                .collect()
        }
    };
    Ok(Plan {
        size: [width, height],
        sampling,
        border: b as u32,
        grid,
        file: size,
        named,
    })
}

impl Plan {
    fn count(&self) -> u32 {
        match self.grid {
            Some([cols, rows]) => cols * rows,
            None => self.named.len() as u32,
        }
    }

    /// Rectangle `i`, in its file's pixels, and its slot's corner.
    fn cell(&self, i: u32) -> (Rect, [u32; 2]) {
        let Some([cols, rows]) = self.grid else {
            return self.named[i as usize];
        };
        let (cw, ch, b) = (self.file[0] / cols, self.file[1] / rows, self.border);
        let rect = Rect {
            name: 0,
            x: i % cols * cw,
            y: i / cols * ch,
            w: cw,
            h: ch,
            pivot: [(cw / 2) as i32, (ch / 2) as i32],
        };
        (rect, [i % cols * (cw + 2 * b), i / cols * (ch + 2 * b)])
    }

    fn cells(&self) -> impl Iterator<Item = (Rect, [u32; 2])> + '_ {
        (0..self.count()).map(|i| self.cell(i))
    }
}

/// Copies into each fully transparent texel of `r` the mean colour of its opaque
/// neighbours within `r`, its alpha left zero, whatever colours that adds: the
/// record's coding is chosen from the finished pixels. It reads only texels
/// with alpha and writes only texels without, so it reads none it wrote.
fn bleed(rgba: &mut [u8], width: u32, r: &Rect, held: Option<&[[u8; 4]]>) {
    let at = |x: u32, y: u32| (y as usize * width as usize + x as usize) * 4;
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            if rgba[at(x, y) + 3] != 0 {
                continue;
            }
            let (mut sum, mut n) = ([0u32; 3], 0);
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                let inside = |v: i64, lo: u32, n: u32| v >= lo.into() && v < (lo + n).into();
                if inside(nx, r.x, r.w) && inside(ny, r.y, r.h) {
                    let p = at(nx as u32, ny as u32);
                    if rgba[p + 3] != 0 {
                        (0..3).for_each(|c| sum[c] += u32::from(rgba[p + c]));
                        n += 1;
                    }
                }
            }
            let mean = sum.map(|s| (s / n.max(1)) as u8);
            let kept =
                held.is_none_or(|h| h.binary_search(&[mean[0], mean[1], mean[2], 0]).is_ok());
            if n > 0 && kept {
                rgba[at(x, y)..at(x, y) + 3].copy_from_slice(&mean);
            }
        }
    }
}

/// Under its seed, the colours of a picture of at most 256, sorted: bleeding
/// then writes none other.
fn held(pixels: &[u8], seeds: Seeds) -> Option<Vec<[u8; 4]>> {
    let held = seeds
        .has(Seed::PaletteHeld)
        .then(|| record::palette(pixels));
    held.flatten().map(|mut p| (p.sort_unstable(), p).1)
}

/// Lays a picture out as `plan` says. Only a linear picture is bled: a nearest
/// sample never mixes a clear texel's colour into an opaque one's.
pub fn lay(img: Image, plan: &Plan, seeds: Seeds) -> Result<Laid, Fault> {
    let bleeds = plan.sampling == Sampling::Linear && !seeds.has(Seed::NoBleed);
    let (width, mut source) = (img.width, img.rgba);
    if bleeds && (plan.border == 0 || seeds.has(Seed::BleedInSource)) {
        let held = held(&source, seeds);
        plan.cells()
            .for_each(|(r, _)| bleed(&mut source, width, &r, held.as_deref()));
    }
    if plan.border == 0 {
        return Ok(Laid {
            size: plan.size,
            sampling: plan.sampling,
            border: 0,
            grid: plan.grid,
            rects: plan.named.iter().map(|c| c.0).collect(),
            pixels: source,
        });
    }
    let (b, [sw, sh]) = (plan.border, plan.size);
    let n = sw as usize * sh as usize;
    let mut sheet = Vec::new();
    if sheet.try_reserve_exact(n * 4).is_err() {
        return Err(settings_fault(format!(
            "is {sw} by {sh} pixels laid out, more than this machine can hold"
        )));
    }
    // What lies between slots is never sampled: the first rectangle's first
    // texel, so it adds no colour.
    let (first, _) = plan.cell(0);
    let at = |x: u32, y: u32, w: u32| (y as usize * w as usize + x as usize) * 4;
    let fill = &source[at(first.x, first.y, width)..][..4];
    (0..n).for_each(|_| sheet.extend_from_slice(fill));
    let mut placed = Vec::new();
    for (r, slot) in plan.cells() {
        let [x0, y0] = [slot[0] + b, slot[1] + b];
        for dy in 0..r.h {
            let from = at(r.x, r.y + dy, width);
            let to = at(x0, y0 + dy, sw);
            sheet[to..to + r.w as usize * 4].copy_from_slice(&source[from..][..r.w as usize * 4]);
        }
        placed.push(Rect { x: x0, y: y0, ..r });
    }
    if bleeds && !seeds.has(Seed::BleedInSource) {
        let held = held(&sheet, seeds);
        placed
            .iter()
            .for_each(|r| bleed(&mut sheet, sw, r, held.as_deref()));
    }
    let around_file = seeds.has(Seed::BorderAroundFile) && plan.grid.is_none();
    let file = Rect {
        x: b,
        y: b,
        w: plan.file[0],
        h: plan.file[1],
        ..Rect::default()
    };
    let rings = match around_file {
        true => std::slice::from_ref(&file),
        false => &placed[..],
    };
    for r in rings {
        for dy in 0..r.h + 2 * b {
            for dx in 0..r.w + 2 * b {
                let ring = dx < b || dy < b || dx >= r.w + b || dy >= r.h + b;
                if ring {
                    let sx = r.x + dx.saturating_sub(b).min(r.w - 1);
                    let sy = r.y + dy.saturating_sub(b).min(r.h - 1);
                    let to = at(r.x - b + dx, r.y - b + dy, sw);
                    sheet.copy_within(at(sx, sy, sw)..at(sx, sy, sw) + 4, to);
                }
            }
        }
    }
    let rects = if plan.grid.is_none() {
        placed
    } else {
        Vec::new()
    };
    Ok(Laid {
        size: plan.size,
        sampling: plan.sampling,
        border: b,
        grid: plan.grid,
        rects,
        pixels: sheet,
    })
}

/// Shelf packing of `sizes`, in order, into rows no wider than `width`: the
/// width and height the rows take, and each one's origin.
fn shelves(sizes: impl Iterator<Item = [u64; 2]>, width: u64) -> ([u64; 2], Vec<[u64; 2]>) {
    let (mut x, mut y, mut shelf, mut widest, mut out) = (0, 0, 0, 0, Vec::new());
    for [w, h] in sizes {
        if x > 0 && x + w > width {
            (x, y, shelf) = (0, y + shelf, 0);
        }
        out.push([x, y]);
        (x, shelf) = (x + w, shelf.max(h));
        widest = widest.max(x);
    }
    ([widest, y + shelf], out)
}

/// A picture to place: its group's place in the order of groups, its array (0
/// nearest, 1 linear), its size and its handle.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub group: usize,
    pub class: usize,
    pub size: [u32; 2],
    pub handle: u64,
}

/// Places each item in a layer of `layer` pixels: by group, then array, tallest
/// first. A group's layers are its own, numbered from zero in each array: a
/// host gives them pool layers when the group arrives. Gives each item's layer
/// and origin, in the items' order, and for each group and array its layers.
#[allow(clippy::type_complexity)]
pub fn place(
    items: &[Item],
    layer: u32,
    groups: usize,
    seeds: Seeds,
) -> (Vec<(u32, [u32; 2])>, Vec<[u32; 2]>) {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|i| {
        let it = &items[*i];
        (
            it.group,
            it.class,
            u32::MAX - it.size[1],
            u32::MAX - it.size[0],
            it.handle,
        )
    });
    let mut out = vec![(0, [0, 0]); items.len()];
    let mut used = vec![[0u32; 2]; groups];
    let mut next = [0u32; 2];
    let mut cursor: [Option<(u32, u32, u32, u32)>; 2] = [None; 2];
    let mut last_group = [usize::MAX; 2];
    for i in order {
        let it = items[i];
        let c = it.class;
        if last_group[c] != it.group && !seeds.has(Seed::GroupsShareLayers) {
            (cursor[c], next[c]) = (None, 0);
        }
        last_group[c] = it.group;
        let [w, h] = it.size;
        let (mut l, mut x, mut y, mut shelf) = cursor[c].unwrap_or((u32::MAX, 0, 0, 0));
        if l != u32::MAX && x > 0 && x + w > layer {
            (x, y, shelf) = (0, y + shelf, 0);
        }
        if l == u32::MAX || y + h > layer {
            (l, x, y, shelf) = (next[c], 0, 0, 0);
            next[c] += 1;
            used[it.group][c] += 1;
        }
        out[i] = (l, [x, y]);
        cursor[c] = Some((l, x + w, y, shelf.max(h)));
    }
    (out, used)
}
