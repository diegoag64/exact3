use exact_game_host::{HostTime, Refusal, ViewFacts};
use exact_gpu_device::*;

/// One target for the mount. Resize retires its previous handles in the same frame.
#[derive(Default)]
pub(super) struct Picture {
    device: Option<(Format, u32)>,
    extent: Option<Size>,
    slot: u32,
    uploads: u8,
}
impl Picture {
    pub fn new(staged: bool) -> Self {
        Self {
            uploads: if staged { 2 } else { 0 },
            ..Self::default()
        }
    }

    pub fn generation(&self) -> Option<u32> {
        self.device.map(|(_, g)| g)
    }

    pub fn install(&mut self, format: Format, generation: u32) -> Result<(), Refusal> {
        if !matches!(format, Format::Rgba8Unorm | Format::Bgra8Unorm)
            || self.device.is_some_and(|(f, _)| f != format)
        {
            return Err(Refusal(
                "mount one RGBA8 or BGRA8 unorm target; keep its format on recovery".into(),
            ));
        }
        if self.device != Some((format, generation)) {
            self.extent = None;
            self.slot = 0;
            if self.uploads == 1 {
                self.uploads = 2;
            }
        }
        self.device = Some((format, generation));
        Ok(())
    }

    pub fn prepare(
        &mut self,
        facts: ViewFacts,
        out: &mut Frame,
    ) -> Result<Option<Handle<Texture>>, Refusal> {
        let (format, generation) = self
            .device
            .ok_or_else(|| Refusal("install the device before drawing".into()))?;
        let [width, height] = facts.pixels()?;
        let size = Size { width, height };
        let tile = Handle::new(0, generation);
        if self.slot == 0 {
            let tile_size = Size {
                width: 8,
                height: 8,
            };
            let rows = if self.uploads == 0 { 8 } else { 4 };
            let area = Rect {
                x: 0,
                y: if self.uploads == 1 { 4 } else { 0 },
                width: 8,
                height: rows,
            };
            let payload = ByteRange {
                offset: 0,
                length: rows * 32,
            };
            let pixel = if format == Format::Rgba8Unorm {
                [192, 64, 16, 255]
            } else {
                [16, 64, 192, 255]
            };
            if self.uploads != 1 {
                out.commands.push(make_texture(
                    tile,
                    tile_size,
                    format,
                    TextureUsage::COPY_DST,
                ));
            }
            out.bytes = pixel.repeat(rows as usize * 8);
            out.commands
                .push(Command::WriteTexture(tile, area, payload, 32, 0));
            if self.uploads == 2 {
                self.uploads = 1;
                return Ok(None);
            }
        }
        if self.extent != Some(size) {
            let next = self
                .slot
                .checked_add(1)
                .ok_or_else(|| Refusal("target slots exhausted; remount the device".into()))?;
            if self.extent.is_some() {
                let old = Handle::new(self.slot, generation);
                out.commands.extend([
                    Command::Destroy(Kind::TextureView, old),
                    Command::Destroy(Kind::Texture, old),
                ]);
            }
            self.slot = next;
            let handle = Handle::new(next, generation);
            out.commands.extend([
                make_texture(
                    handle,
                    size,
                    format,
                    TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_DST,
                ),
                Command::CreateTextureView(Handle::new(next, generation), handle),
            ]);
            self.extent = Some(size);
        }
        if self.uploads == 1 {
            self.uploads = 0;
            return Ok(None);
        }
        Ok(Some(Handle::new(self.slot, generation)))
    }

    pub fn draw(
        &self,
        texture: Handle<Texture>,
        facts: ViewFacts,
        time: HostTime,
        position: i32,
        out: &mut Frame,
    ) {
        let Size { width, height } = self.extent.expect("prepared target");
        let tile = Handle::new(0, texture.generation);
        let view = Handle::new(texture.index, texture.generation);
        let color = ColorAttachment {
            view,
            resolve: None,
            load: ColorLoad::Clear([0., 0., 0., 1.].map(Scalar::new)),
            store: Store::Store,
        };
        let [top, right, bottom, left] = facts.safe.map(|p| (p * facts.scale).round() as u32);
        let x = left.min(width - 1);
        let y = top.min(height - 1);
        let w = width.saturating_sub(right).saturating_sub(x).max(1);
        let h = height.saturating_sub(bottom).saturating_sub(y).max(1);
        let side = 8.min(w).min(h);
        let region = Rect {
            x: 0,
            y: 0,
            width: side,
            height: side,
        };
        let travel = time.0 / 1_000_000 + u64::from(position.unsigned_abs());
        let x = x + (travel % u64::from(w - side + 1)) as u32;
        out.commands.extend([
            Command::BeginRenderPass(PassDesc {
                colors: vec![color],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
            Command::CopyTexture {
                source: tile,
                region,
                target: texture,
                x,
                y,
            },
        ]);
    }
}

fn make_texture(h: Handle<Texture>, size: Size, format: Format, usage: TextureUsage) -> Command {
    let desc = TextureDesc {
        size,
        format,
        usage: usage | TextureUsage::COPY_SRC,
        samples: SampleCount::One,
        layers: 0,
    };
    Command::CreateTexture(h, desc)
}
