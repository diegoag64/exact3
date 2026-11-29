//! A frame's work recorded into one command list (LLP 1187 D4.1), with each resource moved to
//! the state its next use needs.
//!
//! The state tracker is the simplest correct one: one state for a whole resource. A texture
//! keeps its state across frames and is moved explicitly before every use, so it is never
//! promoted implicitly and never decays. A buffer decays to the common state after every
//! submission, so its state starts there in each frame. Reads of a buffer share one state,
//! `GENERIC_READ`.
use crate::{
    D3d12Device, convert,
    ffi::{self, Encoder, Place, Transition},
    objects::{Group, Object, Objects, Pipeline, Texture, find},
};
use exact_gpu_device::*;
use std::{collections::BTreeMap, rc::Rc};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D12::*,
        Dxgi::Common::{DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32_UINT},
    },
};

pub(crate) type State = D3D12_RESOURCE_STATES;
const SAMPLED: State = D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE;
const UPLOAD_CHUNK: u64 = 2 << 20;

type Failed = (u32, &'static str, ffi::Error);

/// A copy into a readback buffer, delivered after its submission completes.
pub(crate) struct Readback {
    pub buffer: Rc<ffi::Resource>,
    id: ReadbackId,
    size: Size,
    format: Format,
    pitch: u32,
}

impl Readback {
    pub fn read(&self, cx: &ffi::Context) -> ffi::Result<ReplyBody> {
        let row = (self.size.width * self.format.bytes_per_pixel()) as usize;
        let rows = self.size.height as usize;
        let pitch = self.pitch as usize;
        let raw = cx.read(&self.buffer, pitch * (rows - 1) + row)?;
        let mut bytes = Vec::with_capacity(row * rows);
        for r in 0..rows {
            bytes.extend_from_slice(&raw[r * pitch..r * pitch + row]);
        }
        Ok(ReplyBody::Readback {
            id: self.id,
            width: self.size.width,
            height: self.size.height,
            format: self.format,
            bytes,
        })
    }
}

/// A native view's 32-bit length. Buffers are at most 2 GiB (preflight), so every bound
/// range fits.
fn length(n: u64, i: u32) -> Result<u32, Failed> {
    u32::try_from(n).map_err(|_| {
        (
            i,
            "view length",
            ffi::Error::from(windows::Win32::Foundation::E_INVALIDARG),
        )
    })
}

/// Whether a frame records anything. Creation alone records nothing: a committed resource is
/// zeroed when it is made.
pub(crate) fn has_work(frame: &Frame) -> bool {
    frame.commands.iter().any(|c| match c {
        Command::WriteBuffer { bytes, .. } => bytes.length != 0,
        Command::WriteTexture(..)
        | Command::WriteTextureMip(..)
        | Command::BeginRenderPass(..)
        | Command::ReadTexture { .. }
        | Command::CopyTexture { .. }
        | Command::Present { .. } => true,
        _ => false,
    })
}

/// The rows of a texture write: its byte pitch in the upload chunk and its size there.
fn upload_rows(texture: &Texture, region: &Rect) -> (u32, u64) {
    let pitch = (region.width * texture.desc.format.bytes_per_pixel())
        .next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    (pitch, u64::from(pitch) * u64::from(region.height))
}

/// The tracked states of one frame: textures over the accepted ones, buffers from common.
struct Tracker<'a> {
    accepted: &'a BTreeMap<u32, State>,
    textures: BTreeMap<u32, State>,
    buffers: BTreeMap<u32, State>,
}

impl Tracker<'_> {
    fn texture(&mut self, index: u32, after: State) -> Option<(State, State)> {
        let before = self
            .textures
            .get(&index)
            .or_else(|| self.accepted.get(&index))
            .copied()
            .unwrap_or(D3D12_RESOURCE_STATE_COMMON);
        (before != after).then(|| {
            self.textures.insert(index, after);
            (before, after)
        })
    }
    fn buffer(&mut self, index: u32, after: State) -> Option<(State, State)> {
        let before = self
            .buffers
            .get(&index)
            .copied()
            .unwrap_or(D3D12_RESOURCE_STATE_COMMON);
        (before != after).then(|| {
            self.buffers.insert(index, after);
            (before, after)
        })
    }
}

/// What a pass has bound and not yet applied.
#[derive(Default)]
struct Bound {
    pipeline: Option<Rc<Pipeline>>,
    groups: BTreeMap<u32, Rc<Group>>,
    groups_dirty: bool,
    vertices: BTreeMap<u32, D3D12_VERTEX_BUFFER_VIEW>,
    vertices_dirty: bool,
}

struct Recorder<'a> {
    device: &'a mut D3d12Device,
    enc: &'a Encoder,
    frame: &'a Frame,
    staged: &'a Objects,
    chunk: Option<Rc<ffi::Resource>>,
    used: u64,
}

pub(crate) type Recorded = (
    BTreeMap<u32, State>,
    Option<Rc<ffi::Resource>>,
    Vec<Readback>,
);

/// Records the frame into `enc`. Nothing it changes on the device is published unless the
/// caller submits: the texture states are returned, and the chunk and readbacks travel with
/// the submission.
pub(crate) fn record(
    device: &mut D3d12Device,
    enc: &Encoder,
    frame: &Frame,
    staged: &Objects,
) -> Result<Recorded, Failed> {
    enc.begin(device.cx()).map_err(|e| (0, "command list", e))?;
    let mut r = Recorder {
        device,
        enc,
        frame,
        staged,
        chunk: None,
        used: 0,
    };
    r.reserve()?;
    let accepted = std::mem::take(&mut r.device.states);
    let mut tracker = Tracker {
        accepted: &accepted,
        textures: BTreeMap::new(),
        buffers: BTreeMap::new(),
    };
    let result = r.commands(&mut tracker);
    let textures = std::mem::take(&mut tracker.textures);
    r.device.states = accepted;
    let readbacks = match result {
        Ok(readbacks) => readbacks,
        Err(e) => {
            r.device.chunks.extend(r.chunk.take());
            return Err(e);
        }
    };
    if let Err(e) = enc.close() {
        r.device.chunks.extend(r.chunk.take());
        return Err((0, "close", e));
    }
    Ok((textures, r.chunk.take(), readbacks))
}

impl Recorder<'_> {
    fn object(&self, kind: Kind, index: u32) -> &Object {
        find(self.staged, &self.device.objects, kind, index)
    }
    fn texture(&self, index: u32) -> Rc<Texture> {
        match self.object(Kind::Texture, index) {
            Object::Texture(t) => t.clone(),
            _ => unreachable!("validated texture"),
        }
    }
    fn buffer(&self, index: u32) -> Rc<ffi::Resource> {
        match self.object(Kind::Buffer, index) {
            Object::Buffer(b) => b.clone(),
            _ => unreachable!("validated buffer"),
        }
    }
    fn view(&self, index: u32) -> Rc<crate::objects::View> {
        match self.object(Kind::TextureView, index) {
            Object::View(v) => v.clone(),
            _ => unreachable!("validated view"),
        }
    }

    /// Takes one upload chunk large enough for every write of the frame: a completed chunk
    /// when one is, else a new one of at least 2 MiB.
    fn reserve(&mut self) -> Result<(), Failed> {
        let mut need = 0u64;
        let frame = self.frame;
        for c in &frame.commands {
            match c {
                Command::WriteBuffer { bytes, .. } => {
                    need = need.next_multiple_of(16) + u64::from(bytes.length);
                }
                Command::WriteTexture(h, region, ..) | Command::WriteTextureMip(h, region, ..) => {
                    let texture = self.texture(h.index);
                    need = need.next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT))
                        + upload_rows(&texture, region).1;
                }
                _ => {}
            }
        }
        if need == 0 {
            return Ok(());
        }
        #[cfg(test)]
        if self.device.seed == crate::tests::Seed::FailReservation {
            return Err((
                0,
                "upload chunk",
                ffi::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY),
            ));
        }
        let chunks = &mut self.device.chunks;
        if let Some(at) = chunks.iter().position(|c| c.size >= need) {
            self.chunk = Some(chunks.swap_remove(at));
            return Ok(());
        }
        let chunk = self
            .device
            .cx()
            .buffer(need.max(UPLOAD_CHUNK), ffi::Memory::Upload)
            .map_err(|e| (0, "upload chunk", e))?;
        self.device.counters.upload_chunks(1);
        self.chunk = Some(Rc::new(chunk));
        Ok(())
    }

    /// Places `bytes` in the chunk at the next multiple of `align` and returns its offset.
    fn upload(
        &mut self,
        align: u64,
        len: u64,
        write: impl FnOnce(&ffi::Context, &ffi::Resource, u64),
    ) -> (Rc<ffi::Resource>, u64) {
        let chunk = self.chunk.clone().expect("reserved for every write");
        let at = self.used.next_multiple_of(align);
        write(self.device.cx(), &chunk, at);
        self.used = at + len;
        self.device.counters.upload_bytes(len);
        (chunk, at)
    }

    fn barriers(&mut self, transitions: &[Transition<'_>]) {
        self.device.counters.barriers(transitions.len() as u64);
        self.enc.barriers(transitions);
    }

    fn move_texture(
        &mut self,
        tracker: &mut Tracker<'_>,
        index: u32,
        texture: &Texture,
        after: State,
    ) {
        if let Some((before, after)) = tracker.texture(index, after) {
            #[cfg(test)]
            if self.device.seed == crate::tests::Seed::SkipCopySourceTransition
                && after == D3D12_RESOURCE_STATE_COPY_SOURCE
            {
                return;
            }
            self.barriers(&[Transition {
                resource: &texture.resource.raw,
                before,
                after,
            }]);
        }
    }

    fn move_buffer(
        &mut self,
        tracker: &mut Tracker<'_>,
        index: u32,
        buffer: &ffi::Resource,
        after: State,
    ) {
        if let Some((before, after)) = tracker.buffer(index, after) {
            self.barriers(&[Transition {
                resource: &buffer.raw,
                before,
                after,
            }]);
        }
    }

    fn commands(&mut self, tracker: &mut Tracker<'_>) -> Result<Vec<Readback>, Failed> {
        let mut readbacks = Vec::new();
        let mut pass: Option<(PassDesc, Size)> = None;
        let mut bound = Bound::default();
        let frame = self.frame;
        for (i, c) in frame.commands.iter().enumerate() {
            let i = i as u32;
            match c {
                Command::WriteBuffer {
                    buffer,
                    offset,
                    bytes,
                } if bytes.length != 0 => {
                    let data = arena(frame, *bytes).expect("validated range");
                    let target = self.buffer(buffer.index);
                    self.move_buffer(
                        tracker,
                        buffer.index,
                        &target,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    );
                    let (chunk, at) = self.upload(16, data.len() as u64, |cx, chunk, at| {
                        cx.upload(chunk, at, data)
                    });
                    self.enc
                        .copy_buffer(&target, *offset, &chunk, at, data.len() as u64);
                }
                Command::WriteTexture(h, region, bytes, row, layer)
                | Command::WriteTextureMip(h, region, bytes, row, layer, _) => {
                    let mip = match c {
                        Command::WriteTextureMip(.., mip) => *mip,
                        _ => 0,
                    };
                    let texture = self.texture(h.index);
                    let data = arena(frame, *bytes).expect("validated range");
                    let (pitch, len) = upload_rows(&texture, region);
                    let width = (region.width * texture.desc.format.bytes_per_pixel()) as usize;
                    let source = *row as usize;
                    let (chunk, at) = self.upload(
                        u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT),
                        len,
                        |cx, chunk, at| {
                            for r in 0..region.height as usize {
                                let from = &data[r * source..r * source + width];
                                cx.upload(chunk, at + (r * pitch as usize) as u64, from);
                            }
                        },
                    );
                    let subresource = mip + layer * texture.levels;
                    let (mut footprint, _) =
                        self.device.cx().footprint(&texture.native, subresource);
                    footprint.Offset = at;
                    footprint.Footprint.Width = region.width;
                    footprint.Footprint.Height = region.height;
                    footprint.Footprint.Depth = 1;
                    footprint.Footprint.RowPitch = pitch;
                    self.move_texture(tracker, h.index, &texture, D3D12_RESOURCE_STATE_COPY_DEST);
                    self.enc.copy_texture(
                        Place::Subresource(&texture.resource.raw, subresource),
                        region.x,
                        region.y,
                        Place::Footprint(&chunk.raw, footprint),
                        None,
                    );
                }
                Command::CopyTexture {
                    source,
                    region,
                    target,
                    x,
                    y,
                } => {
                    let (from, to) = (self.texture(source.index), self.texture(target.index));
                    self.move_texture(
                        tracker,
                        source.index,
                        &from,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    );
                    self.move_texture(tracker, target.index, &to, D3D12_RESOURCE_STATE_COPY_DEST);
                    let whole = (region.x, region.y, region.width, region.height)
                        == (0, 0, from.desc.size.width, from.desc.size.height);
                    let area = D3D12_BOX {
                        left: region.x,
                        top: region.y,
                        front: 0,
                        right: region.x + region.width,
                        bottom: region.y + region.height,
                        back: 1,
                    };
                    self.enc.copy_texture(
                        Place::Subresource(&to.resource.raw, 0),
                        *x,
                        *y,
                        Place::Subresource(&from.resource.raw, 0),
                        (!whole).then_some(area),
                    );
                }
                Command::ReadTexture { texture, into } => {
                    let source = self.texture(texture.index);
                    self.move_texture(
                        tracker,
                        texture.index,
                        &source,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    );
                    let (footprint, total) = self.device.cx().footprint(&source.native, 0);
                    let pool = &mut self.device.readback_buffers;
                    let buffer = match pool.iter().position(|b| b.size >= total) {
                        Some(at) => pool.swap_remove(at),
                        None => {
                            let made = self
                                .device
                                .cx()
                                .buffer(total, ffi::Memory::Readback)
                                .map_err(|e| (i, "readback buffer", e))?;
                            self.device.counters.readback_buffers(1);
                            Rc::new(made)
                        }
                    };
                    self.enc.copy_texture(
                        Place::Footprint(&buffer.raw, footprint),
                        0,
                        0,
                        Place::Subresource(&source.resource.raw, 0),
                        None,
                    );
                    readbacks.push(Readback {
                        buffer,
                        id: *into,
                        size: source.desc.size,
                        format: source.desc.format,
                        pitch: footprint.Footprint.RowPitch,
                    });
                }
                Command::Present {
                    target: PresentTarget::SharedTexture(h),
                } => {
                    let texture = self.texture(h.index);
                    self.move_texture(tracker, h.index, &texture, SAMPLED);
                }
                Command::Present { .. } => unreachable!("refused by preflight"),
                Command::BeginRenderPass(desc) => {
                    let size = self.begin_pass(tracker, desc);
                    pass = Some((desc.clone(), size));
                    bound = Bound::default();
                }
                Command::EndRenderPass => {
                    let (desc, _) = pass.take().expect("validated pass");
                    self.end_pass(tracker, &desc);
                }
                Command::SetPipeline(h) => {
                    let Object::Pipeline(p) = self.object(Kind::RenderPipeline, h.index) else {
                        unreachable!("validated pipeline")
                    };
                    let p = p.clone();
                    self.enc.pipeline(&p.state, &p.layout.root, p.topology);
                    bound.pipeline = Some(p);
                    bound.groups_dirty = true;
                    bound.vertices_dirty = true;
                }
                Command::SetBindGroup(slot, h) => {
                    let Object::Group(g) = self.object(Kind::BindGroup, h.index) else {
                        unreachable!("validated group")
                    };
                    let g = g.clone();
                    for (index, buffer) in &g.buffers {
                        self.move_buffer(
                            tracker,
                            *index,
                            buffer,
                            D3D12_RESOURCE_STATE_GENERIC_READ,
                        );
                    }
                    bound.groups.insert(*slot, g);
                    bound.groups_dirty = true;
                }
                Command::SetVertexBuffer(slot, h, offset, size) => {
                    let buffer = self.buffer(h.index);
                    self.move_buffer(tracker, h.index, &buffer, D3D12_RESOURCE_STATE_GENERIC_READ);
                    let view = D3D12_VERTEX_BUFFER_VIEW {
                        BufferLocation: buffer.va + offset,
                        SizeInBytes: length(*size, i)?,
                        StrideInBytes: 0,
                    };
                    bound.vertices.insert(*slot, view);
                    bound.vertices_dirty = true;
                }
                Command::SetIndexBuffer(h, format, offset, size) => {
                    let buffer = self.buffer(h.index);
                    self.move_buffer(tracker, h.index, &buffer, D3D12_RESOURCE_STATE_GENERIC_READ);
                    self.enc.index_buffer(D3D12_INDEX_BUFFER_VIEW {
                        BufferLocation: buffer.va + offset,
                        SizeInBytes: length(*size, i)?,
                        Format: match format {
                            IndexFormat::Uint16 => DXGI_FORMAT_R16_UINT,
                            IndexFormat::Uint32 => DXGI_FORMAT_R32_UINT,
                        },
                    });
                }
                Command::SetViewport(v) => self.enc.viewport(D3D12_VIEWPORT {
                    TopLeftX: v.x.value(),
                    TopLeftY: v.y.value(),
                    Width: v.width.value(),
                    Height: v.height.value(),
                    MinDepth: v.min_depth.value(),
                    MaxDepth: v.max_depth.value(),
                }),
                Command::SetScissor(s) => self.enc.scissor(RECT {
                    left: s.x as i32,
                    top: s.y as i32,
                    right: (s.x + s.width) as i32,
                    bottom: (s.y + s.height) as i32,
                }),
                Command::SetBlendConstant(k) => self.enc.blend_constant([
                    k.red.value(),
                    k.green.value(),
                    k.blue.value(),
                    k.alpha.value(),
                ]),
                Command::Draw(vertices, instances) => {
                    self.apply(&mut bound);
                    self.enc
                        .special_constants([vertices.start, instances.start, 0]);
                    self.enc.draw(
                        vertices.end - vertices.start,
                        instances.end - instances.start,
                        vertices.start,
                        instances.start,
                    );
                    self.device.counters.draws(1);
                }
                Command::DrawIndexed(indices, base, instances) => {
                    self.apply(&mut bound);
                    self.enc
                        .special_constants([*base as u32, instances.start, 0]);
                    self.enc.draw_indexed(
                        indices.end - indices.start,
                        instances.end - instances.start,
                        indices.start,
                        *base,
                        instances.start,
                    );
                    self.device.counters.draws(1);
                }
                Command::DrawIndirect(..) | Command::DrawIndexedIndirect(..) => {
                    unreachable!("indirect draws need an ungranted capability")
                }
                _ => {}
            }
        }
        Ok(readbacks)
    }

    /// Binds what changed since the last draw: every group after a pipeline change, and the
    /// vertex buffers with the bound pipeline's strides.
    fn apply(&mut self, bound: &mut Bound) {
        let pipeline = bound.pipeline.clone().expect("validated pipeline");
        if bound.groups_dirty {
            for (slot, group) in &bound.groups {
                let Some(&(views, samplers)) = pipeline.layout.tables.get(*slot as usize) else {
                    continue;
                };
                if let (Some(p), Some((start, _))) = (views, group.views) {
                    self.enc.table(p, self.device.cx().views.gpu(start));
                }
                if let (Some(p), Some((start, _))) = (samplers, group.samplers) {
                    self.enc.table(p, self.device.cx().samplers.gpu(start));
                }
            }
            bound.groups_dirty = false;
        }
        if bound.vertices_dirty {
            for (slot, view) in &bound.vertices {
                let Some(&stride) = pipeline.strides.get(*slot as usize) else {
                    continue;
                };
                let view = D3D12_VERTEX_BUFFER_VIEW {
                    StrideInBytes: stride,
                    ..*view
                };
                self.enc.vertex_buffers(*slot, &[view]);
            }
            bound.vertices_dirty = false;
        }
    }

    fn begin_pass(&mut self, tracker: &mut Tracker<'_>, desc: &PassDesc) -> Size {
        let mut colors = Vec::new();
        let mut size = None;
        for a in &desc.colors {
            let view = self.view(a.view.index);
            self.move_texture(
                tracker,
                view.index,
                &view.texture,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
            let handle = self
                .device
                .cx()
                .rtv
                .cpu(view.target.expect("attachment view"));
            if let ColorLoad::Clear(c) = &a.load {
                self.enc.clear_color(handle, c.map(|v| v.value()));
            }
            colors.push(handle);
            size.get_or_insert(view.texture.desc.size);
        }
        let depth = desc.depth.as_ref().map(|a| {
            let view = self.view(a.view.index);
            self.move_texture(
                tracker,
                view.index,
                &view.texture,
                D3D12_RESOURCE_STATE_DEPTH_WRITE,
            );
            let handle = self
                .device
                .cx()
                .dsv
                .cpu(view.target.expect("attachment view"));
            if let DepthLoad::Clear(d) = &a.load {
                self.enc.clear_depth(handle, d.value());
            }
            size.get_or_insert(view.texture.desc.size);
            handle
        });
        for t in &desc.reads {
            let texture = self.texture(t.index);
            self.move_texture(tracker, t.index, &texture, SAMPLED);
        }
        self.enc.targets(&colors, depth);
        let size = size.expect("validated attachment");
        self.enc.viewport(D3D12_VIEWPORT {
            TopLeftX: 0.,
            TopLeftY: 0.,
            Width: size.width as f32,
            Height: size.height as f32,
            MinDepth: 0.,
            MaxDepth: 1.,
        });
        self.enc.scissor(RECT {
            left: 0,
            top: 0,
            right: size.width as i32,
            bottom: size.height as i32,
        });
        size
    }

    /// Resolves, then zeroes every attachment the pass discards: a discarded texture reads
    /// as zero, as on the reference.
    fn end_pass(&mut self, tracker: &mut Tracker<'_>, desc: &PassDesc) {
        for a in &desc.colors {
            let Some(resolve) = a.resolve else { continue };
            let (src, dst) = (self.view(a.view.index), self.view(resolve.index));
            self.move_texture(
                tracker,
                src.index,
                &src.texture,
                D3D12_RESOURCE_STATE_RESOLVE_SOURCE,
            );
            self.move_texture(
                tracker,
                dst.index,
                &dst.texture,
                D3D12_RESOURCE_STATE_RESOLVE_DEST,
            );
            self.enc.resolve(
                &dst.texture.resource,
                &src.texture.resource,
                convert::view_format(src.texture.desc.format),
            );
        }
        for a in desc.colors.iter().filter(|a| a.store == Store::Discard) {
            let view = self.view(a.view.index);
            self.move_texture(
                tracker,
                view.index,
                &view.texture,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
            let handle = self
                .device
                .cx()
                .rtv
                .cpu(view.target.expect("attachment view"));
            self.enc.clear_color(handle, [0.; 4]);
        }
        if let Some(a) = desc.depth.as_ref().filter(|a| a.store == Store::Discard) {
            let view = self.view(a.view.index);
            self.move_texture(
                tracker,
                view.index,
                &view.texture,
                D3D12_RESOURCE_STATE_DEPTH_WRITE,
            );
            let handle = self
                .device
                .cx()
                .dsv
                .cpu(view.target.expect("attachment view"));
            self.enc.clear_depth(handle, 0.);
        }
    }
}
