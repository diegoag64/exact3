//! Presentation frame data shared with producers without depending on one.
pub use exact_game_asset::Picture;

/// One particle frame; the producer resolves its atlas or file bounds as for a sprite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Cell(u16),
    Rect([u32; 4]),
    Picture { picture: Picture, frame: u32 },
}

/// Optional 2D surface code; a cell-only installation retains its original shader.
#[doc(hidden)]
pub const REGION_VERTEX: &str = r#"
if particle.frame != 0xffffffffu {
    if fx_word(record.word0, 35u) != 0u {
        let f = record.word0 + fx_word(record.word0, 35u) + particle.frame;
        let c = corners[vertex % 6u] + vec2f(0.5);
        let low = vec2f(fx_float(f, 4u), fx_float(f, 5u));
        let high = vec2f(fx_float(f, 6u), fx_float(f, 7u));
        out.uv_or_local = mix(low, high, vec2f(c.x, 1.0 - c.y));
        out.meta_word = fx_word(f, 11u);
        if out.meta_word == 13u { out.colour = vec4f(1.0, 0.0, 1.0, out.colour.a); }
        let pivot = vec2f(fx_float(f, 2u), fx_float(f, 3u));
        let delta = (vec2f(0.5) - pivot) * particle.size * vec2f(1.0, 1.0 + stretch * speed);
        let rotated = vec2f(delta.x * cos(angle) - delta.y * sin(angle), delta.x * sin(angle) + delta.y * cos(angle));
        out.position = depth_2d(exact_clip(center + vec3f(local + rotated, 0.0)), record.word1);
        return out;
    }
"#;
#[doc(hidden)]
pub const REGION_PICTURE: &str = r#"
fn particle_picture(in: VertexOut) -> vec4f {
    let kind = in.meta_word & 15u;
    let blend = 1u;
    if (kind == 0u) {
        return textureSampleLevel(sprite_atlas, sprite_sampler, in.uv_or_local, 0.0) * in.colour;
    }
    return vec4f(0.0);
}
"#;

/// Explicit frames over an effect's life; the cell-run shorthand keeps its own representation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramedEffect {
    pub effect: crate::Effect,
    pub frames: &'static [Frame],
}
impl FramedEffect {
    /// Defines a framed particle effect without changing the cell-only content layout.
    pub const fn definition(self) -> crate::Definition {
        crate::Definition::Framed(self.effect, self.frames)
    }
}

impl crate::Table {
    /// Appends resolved region payloads and fixes each effect's relative frame-run offset.
    pub fn pack_regions(
        &self,
        payloads: &mut Vec<[u8; 48]>,
        mut resolve: impl FnMut(Frame) -> [u8; 48],
    ) {
        for (at, (row, _)) in self.rows().iter().enumerate() {
            if let crate::Definition::Framed(_, frames) = row.definition {
                let offset = payloads.len() as u32 - at as u32 * 4;
                payloads[at * 4 + 2][44..48].copy_from_slice(&offset.to_le_bytes());
                payloads.extend(frames.iter().copied().map(&mut resolve));
            }
        }
    }
}

impl crate::Definition {
    pub(crate) const fn regions_valid(self, cells: u32) -> bool {
        if let Self::Framed(_, frames) = self {
            if frames.is_empty() || frames.len() > u32::MAX as usize {
                return false;
            }
            let mut at = 0;
            while at < frames.len() {
                if let Frame::Cell(cell) = frames[at] {
                    if cell as u32 >= cells {
                        return false;
                    }
                }
                at += 1;
            }
        }
        true
    }
}
