//! Pictures a host writes after start, in layers of two array textures (LLP 1183.006
//! B9): one sampled nearest and one linear, each bound only when a game asks for it.
//! A record's kind names the array and its glyph byte the layer, so sprites of
//! either array and of the computed atlas are one ordered batch.

use crate::{refusal, Region};
use exact_game_asset::{Arrival, Missed, Sampling, Shelf};
use exact_game_render_core::{Filter, Registrar, Renderer, Reported, ViewMath};

/// The most layers an array holds: WebGPU's least limit, and what a record's byte names.
pub const MAX_LAYERS: u32 = 256;
/// A record's kind for a sprite of the nearest array, then of the linear one.
pub(crate) const KIND_NEAREST: u32 = 11;
pub(crate) const KIND_LINEAR: u32 = 12;
const BINDINGS: [u32; 2] = [6, 7];
const NAMES: [&str; 2] = ["sprites.nearest", "sprites.linear"];

/// What only sprites that ask for layers reach (`Sprites::layers`): a page whose
/// sprites ask for none links none of it.
pub(crate) trait Pictures: 'static {
    fn ask(&mut self, filter: Filter, layers: Layers);
    fn shelve(&mut self, shelf: Shelf);
    /// Registers the arrays and returns the shader that samples them.
    fn register(&self, r: &mut Registrar<'_>, source: String) -> String;
    /// A sprite of a layer or a picture: none for a picture not arrived.
    fn place(&self, region: Region, flip: [bool; 2]) -> Option<([f32; 4], [u8; 4], u32)>;
    fn pixels(&mut self, binding: u32, layer: u32) -> &mut [u8];
    /// The look report of the sprites, plain or pixel art, reading a layered
    /// sprite's colour from the pixels kept now.
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>, pixel_art: bool);
}

/// The nearest array's layers and the linear array's, each where asked for, and
/// the shelf that places pictures by handle in them.
pub(crate) struct Arrays(pub [Option<Layers>; 2], pub Option<Shelf>);

impl Pictures for Arrays {
    fn ask(&mut self, filter: Filter, layers: Layers) {
        self.0[of(filter)] = Some(layers);
    }

    fn shelve(&mut self, shelf: Shelf) {
        self.1 = Some(shelf);
    }

    /// Registers each array asked for, the linear sampler with the linear array, and
    /// the shader that declares them and samples a sprite of either at its layer, by
    /// explicit level so the choice may be made per fragment.
    fn register(&self, r: &mut Registrar<'_>, source: String) -> String {
        let layers = &self.0;
        for (i, l) in layers.iter().enumerate() {
            if let Some(l) = l {
                r.array(BINDINGS[i], NAMES[i], l.size, l.count);
            }
        }
        if layers[1].is_some() {
            r.sampler(8, Filter::Linear);
        }
        let mut declared = String::from("@group(1) @binding(2) var sprite_sampler: sampler;");
        let mut sampled = String::new();
        let arrays = [
            ("sprite_nearest", "sprite_sampler", KIND_NEAREST),
            ("sprite_linear", "sprite_linear_sampler", KIND_LINEAR),
        ];
        for (i, (texture, sampler, kind)) in arrays.into_iter().enumerate() {
            if layers[i].is_none() {
                continue;
            }
            let binding = BINDINGS[i];
            declared +=
                &format!("\n@group(1) @binding({binding}) var {texture}: texture_2d_array<f32>;");
            sampled += &format!("    if (kind == {kind}u) {{ let s = textureSampleLevel({texture}, {sampler}, in.uv_or_local, (in.meta_word >> 8u) & 0xffu, 0.0) * in.colour; return select(s, vec4f(s.rgb, 1.0), blend == 0u); }}\n");
        }
        if layers[1].is_some() {
            declared += "\n@group(1) @binding(8) var sprite_linear_sampler: sampler;";
        }
        sampled += "    if (kind == 0u) {";
        source
            .replace(
                "@group(1) @binding(2) var sprite_sampler: sampler;",
                &declared,
            )
            .replace("if (kind <= 1u", "if (kind <= 1u || kind >= 11u")
            .replace("    if (kind == 0u) {", &sampled)
    }

    /// A sprite of a layer: its texture coordinates, its rectangle's first pixel
    /// (`x | y << 16`, where the look report reads its colour), and its record's
    /// kind and layer byte as they are added to the record's word.
    fn place(&self, region: Region, flip: [bool; 2]) -> Option<([f32; 4], [u8; 4], u32)> {
        let (filter, layer, rect) = match region {
            Region::Layer {
                filter,
                layer,
                rect,
            } => (filter, layer, rect),
            Region::Picture { picture, frame } => {
                let (sampling, layer, rect) = self.1.as_ref()?.placed(picture.0, frame)?;
                let linear = sampling == Sampling::Linear;
                (
                    [Filter::Nearest, Filter::Linear][usize::from(linear)],
                    layer,
                    rect,
                )
            }
            _ => unreachable!("a sprite of the atlas is placed by the atlas"),
        };
        let [x, y, w, h] = rect;
        let l = self.0[of(filter)].as_ref();
        let (count, size) = l.map_or((0, [0, 0]), |l| (l.count, l.size));
        let inside = |at: u32, len: u32, side: u32| {
            len > 0 && at.checked_add(len).is_some_and(|e| e <= side)
        };
        if !(layer < count && inside(x, w, size[0]) && inside(y, h, size[1])) {
            refusal::layer(layer, count, size[0], size[1]);
        }
        let kind = [KIND_NEAREST, KIND_LINEAR][of(filter)];
        let at = (x | y << 16).to_le_bytes();
        Some((crate::uv(rect, size, flip), at, kind | layer << 8))
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>, pixel_art: bool) {
        match pixel_art {
            true => crate::pixel::report(view, out, self),
            false => crate::report::place(view, out, self),
        }
    }

    /// The pixels kept of a layer, for the core to write into and copy from.
    fn pixels(&mut self, binding: u32, layer: u32) -> &mut [u8] {
        let i = BINDINGS.iter().position(|&b| b == binding);
        let Some(l) = i.and_then(|i| self.0[i].as_mut()) else {
            return &mut [];
        };
        let bytes = l.size[0] as usize * l.size[1] as usize * 4;
        let at = layer as usize * bytes;
        &mut l.pixels[at..at + bytes]
    }
}

/// A layered sprite's colour is the pixel kept now at the place its payload holds
/// (`x | y << 16`); any other record's is the sample its payload holds.
impl crate::report::Sample for Arrays {
    fn sample(&self, word1: u32, held: [u8; 4]) -> [u8; 4] {
        let kind = word1 & 0xF;
        let l = self.0[usize::from(kind == KIND_LINEAR)].as_ref();
        let Some(l) = l.filter(|_| kind == KIND_NEAREST || kind == KIND_LINEAR) else {
            return held;
        };
        let (layer, at) = ((word1 >> 8) & 0xFF, u32::from_le_bytes(held));
        let [x, y] = [at & 0xFFFF, at >> 16];
        let at = ((layer * l.size[1] + y) as usize * l.size[0] as usize + x as usize) * 4;
        l.pixels[at..at + 4].try_into().expect("rgba pixel")
    }
}

/// The layers of one kind, and the pixels the producer keeps of them.
pub(crate) struct Layers {
    size: [u32; 2],
    count: u32,
    pixels: Vec<u8>,
}

/// The nearest array's place, then the linear one's.
fn of(filter: Filter) -> usize {
    usize::from(filter == Filter::Linear)
}

impl Layers {
    /// `count` layers of `size` pixels, transparent.
    pub(crate) fn new(count: u32, size: [u32; 2]) -> Layers {
        if count == 0 || count > MAX_LAYERS || size.contains(&0) {
            refusal::layers(count, MAX_LAYERS, size[0], size[1]);
        }
        let bytes = size[0] as usize * size[1] as usize * 4 * count as usize;
        let pixels = vec![0; bytes];
        Layers {
            size,
            count,
            pixels,
        }
    }
}

/// Writes `rgba`, four bytes a pixel row by row, into the rectangle `[x, y, width,
/// height]` of a layer of the `filter` array of the renderer's sprites: they keep
/// it, and the frames that follow write it to the device, at most the renderer's
/// bound a frame (`Renderer::layer_bound`).
///
/// # Panics
/// As `Renderer::write_layer`: when the sprites asked for no such layer, or the
/// rectangle or the bytes do not fit it.
pub fn write(renderer: &mut Renderer, filter: Filter, layer: u32, rect: [u32; 4], rgba: &[u8]) {
    renderer.write_layer(NAMES[of(filter)], layer, rect, rgba);
}

/// One step of `arrival` into the renderer's sprites ([`write`]): true once
/// every record of `start` is written.
pub fn arrive(renderer: &mut Renderer, arrival: &mut Arrival) -> Result<bool, Missed> {
    arrival.step(&mut |sampling, layer, rect, rows| {
        renderer.write_layer(NAMES[sampling as usize], layer, rect, rows);
    })
}
