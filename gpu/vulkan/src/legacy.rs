//! The render-pass and framebuffer cache for one device. A frame stages only the misses.
use crate::{Counters, PipelineDesc, SampleCount, Store, convert as cv, ffi};
use ash::vk;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Attachment {
    format: vk::Format,
    samples: vk::SampleCountFlags,
    layout: vk::ImageLayout,
    load: vk::AttachmentLoadOp,
    store: vk::AttachmentStoreOp,
}

impl Attachment {
    fn new(
        format: vk::Format,
        samples: vk::SampleCountFlags,
        layout: vk::ImageLayout,
        load: vk::AttachmentLoadOp,
        store: vk::AttachmentStoreOp,
    ) -> Self {
        Self {
            format,
            samples,
            layout,
            load,
            store,
        }
    }

    fn description(self) -> vk::AttachmentDescription {
        vk::AttachmentDescription::default()
            .format(self.format)
            .samples(self.samples)
            .load_op(self.load)
            .store_op(self.store)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(self.layout)
            .final_layout(self.layout)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PassKey {
    colors: Vec<(Attachment, Option<Attachment>)>,
    depth: Option<Attachment>,
}

impl PassKey {
    pub fn pipeline(desc: &PipelineDesc) -> Self {
        // Compatibility ignores load and store; a multisampled attachment is not stored.
        let store = if desc.samples == SampleCount::One {
            Store::Store
        } else {
            Store::Discard
        };
        let canonical = |format, layout| {
            Attachment::new(
                cv::format(format),
                cv::samples(desc.samples),
                layout,
                vk::AttachmentLoadOp::CLEAR,
                cv::store(store),
            )
        };
        Self {
            colors: desc
                .targets
                .iter()
                .map(|t| {
                    (
                        canonical(t.format, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL),
                        None,
                    )
                })
                .collect(),
            depth: desc
                .depth
                .as_ref()
                .map(|d| canonical(d.format, vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL)),
        }
    }

    fn make(&self, cx: &Rc<ffi::Context>) -> ffi::Result<ffi::Owned<vk::RenderPass>> {
        let mut attachments = Vec::new();
        let mut add = |attachment: Attachment| {
            let reference = vk::AttachmentReference {
                attachment: attachments.len() as u32,
                layout: attachment.layout,
            };
            attachments.push(attachment.description());
            reference
        };
        let mut colors = Vec::new();
        let mut resolves = Vec::new();
        for &(color, resolve) in &self.colors {
            colors.push(add(color));
            resolves.push(resolve.map_or(
                vk::AttachmentReference {
                    attachment: vk::ATTACHMENT_UNUSED,
                    layout: vk::ImageLayout::UNDEFINED,
                },
                &mut add,
            ));
        }
        let depth = self.depth.map(add);
        if resolves
            .iter()
            .all(|r| r.attachment == vk::ATTACHMENT_UNUSED)
        {
            resolves.clear();
        }
        cx.render_pass(
            &attachments,
            &colors,
            &resolves,
            depth,
            cx.pass_mask(colors.is_empty()),
        )
    }
}

/// The executor's identity of a texture view.
pub(super) type ViewId = u64;

// A hole marks a color without a resolve, and the last slot is always depth. Formats
// and samples follow from the views. Compatible passes can share a framebuffer.
type Views = Vec<Option<ViewId>>;

/// Past this many render passes, or framebuffers, the cache evicts what no submission has used
/// since the last completed serial, least recently used first.
pub(super) const BOUND: usize = 32;

/// A cached object and the last serial that used it.
type Entry<T> = (ffi::Owned<T>, u64);

impl PassKey {
    /// A pass of this key that no cache holds, for the warming pipeline.
    pub fn alone(&self, cx: &Rc<ffi::Context>) -> ffi::Result<ffi::Owned<vk::RenderPass>> {
        self.make(cx)
    }
}

#[derive(Default)]
pub(super) struct Cache {
    framebuffers: BTreeMap<Rc<Views>, Entry<vk::Framebuffer>>,
    passes: BTreeMap<Rc<PassKey>, Entry<vk::RenderPass>>,
    by_view: BTreeMap<ViewId, BTreeSet<Rc<Views>>>,
    /// Live objects a pending frame used.
    used: (Vec<Rc<PassKey>>, Vec<Rc<Views>>),
    #[cfg(test)]
    pub unbounded: bool,
}

/// Removes the least recently used entries past the bound that no pending submission uses.
fn evict<K: Ord + Clone, T: ffi::Destroy>(
    map: &mut BTreeMap<K, Entry<T>>,
    completed: u64,
) -> Vec<K> {
    let mut evicted = Vec::new();
    while map.len() > BOUND {
        let oldest = map
            .iter()
            .filter(|(_, e)| e.1 <= completed)
            .min_by_key(|(_, e)| e.1);
        let Some(key) = oldest.map(|(k, _)| k.clone()) else {
            break;
        };
        map.remove(&key);
        evicted.push(key);
    }
    evicted
}

impl Cache {
    #[cfg(all(test, feature = "corpus"))]
    pub fn counts(&self) -> (usize, usize) {
        (self.passes.len(), self.framebuffers.len())
    }

    /// Takes a frame's new objects and its uses of live ones, as used by `serial`.
    pub fn commit(&mut self, pending: Self, serial: u64) {
        let (passes, framebuffers) = pending.used;
        for key in passes {
            self.passes.get_mut(&key).expect("used live pass").1 = serial;
        }
        for key in framebuffers {
            self.framebuffers
                .get_mut(&key)
                .expect("used live framebuffer")
                .1 = serial;
        }
        let passes = pending.passes.into_iter();
        self.passes
            .extend(passes.map(|(k, (object, _))| (k, (object, serial))));
        let framebuffers = pending.framebuffers.into_iter();
        self.framebuffers
            .extend(framebuffers.map(|(k, (object, _))| (k, (object, serial))));
        for (view, keys) in pending.by_view {
            self.by_view.entry(view).or_default().extend(keys);
        }
    }

    pub fn evict(&mut self, completed: u64) {
        #[cfg(test)]
        if self.unbounded {
            return;
        }
        evict(&mut self.passes, completed);
        for key in evict(&mut self.framebuffers, completed) {
            self.unlink(&key);
        }
    }

    fn unlink(&mut self, key: &Rc<Views>) {
        for view in key.iter().flatten() {
            if let Some(keys) = self.by_view.get_mut(view) {
                keys.remove(key);
                if keys.is_empty() {
                    self.by_view.remove(view);
                }
            }
        }
    }

    pub fn retire(&mut self, view: ViewId) {
        for key in self.by_view.get(&view).cloned().unwrap_or_default() {
            self.framebuffers.remove(&key);
            self.unlink(&key);
        }
    }
}

pub(super) struct Passes<'a> {
    pub live: &'a Cache,
    pub pending: &'a mut Cache,
}

impl Passes<'_> {
    pub fn pass(
        &mut self,
        cx: &Rc<ffi::Context>,
        key: PassKey,
        count: &mut Counters,
    ) -> ffi::Result<vk::RenderPass> {
        if let Some((key, pass)) = self.live.passes.get_key_value(&key) {
            self.pending.used.0.push(key.clone());
            return Ok(pass.0.raw);
        }
        if let Some(pass) = self.pending.passes.get(&key) {
            return Ok(pass.0.raw);
        }
        let pass = key.make(cx)?;
        let raw = pass.raw;
        self.pending.passes.insert(Rc::new(key), (pass, 0));
        count.render_passes(1);
        Ok(raw)
    }

    pub fn begin(
        &mut self,
        encoder: &ffi::Encoder,
        area: vk::Rect2D,
        colors: impl Iterator<
            Item = (
                vk::RenderingAttachmentInfo<'static>,
                (vk::Format, ViewId, Option<ViewId>),
            ),
        >,
        depth: Option<(&(vk::RenderingAttachmentInfo<'_>, vk::Format), ViewId)>,
        samples: vk::SampleCountFlags,
        count: &mut Counters,
    ) -> ffi::Result<()> {
        let mut views = Vec::new();
        let mut raw = Vec::new();
        let mut clears = Vec::new();
        let mut last_clear = 0;
        let attachment = |a: &vk::RenderingAttachmentInfo<'_>, format| {
            Attachment::new(format, samples, a.image_layout, a.load_op, a.store_op)
        };
        let mut key = PassKey {
            colors: Vec::new(),
            depth: None,
        };
        for (a, (format, id, resolve_id)) in colors {
            views.push(Some(id));
            raw.push(a.image_view);
            clears.push(a.clear_value);
            if a.load_op == vk::AttachmentLoadOp::CLEAR {
                last_clear = clears.len();
            }
            let color = attachment(&a, format);
            let resolve = (a.resolve_image_view != vk::ImageView::null()).then(|| {
                Attachment::new(
                    format,
                    vk::SampleCountFlags::TYPE_1,
                    a.resolve_image_layout,
                    vk::AttachmentLoadOp::DONT_CARE,
                    vk::AttachmentStoreOp::STORE,
                )
            });
            // The clear-value indices mirror the attachments, including resolved attachments.
            views.push(resolve.and(resolve_id));
            if resolve.is_some() {
                raw.push(a.resolve_image_view);
                clears.push(vk::ClearValue::default());
            }
            key.colors.push((color, resolve));
        }
        key.depth = depth.map(|((a, format), id)| {
            views.push(Some(id));
            raw.push(a.image_view);
            clears.push(a.clear_value);
            if a.load_op == vk::AttachmentLoadOp::CLEAR {
                last_clear = clears.len();
            }
            attachment(a, *format)
        });
        if depth.is_none() {
            views.push(None);
        }
        clears.truncate(last_clear);
        let render_pass = self.pass(&encoder.cx, key, count)?;
        let framebuffer =
            self.framebuffer(&encoder.cx, (views, raw), render_pass, area.extent, count)?;
        encoder.start_legacy_pass(
            &vk::RenderPassBeginInfo::default()
                .render_pass(render_pass)
                .framebuffer(framebuffer)
                .render_area(area)
                .clear_values(&clears),
        );
        Ok(())
    }

    fn framebuffer(
        &mut self,
        cx: &Rc<ffi::Context>,
        (key, attachments): (Views, Vec<vk::ImageView>),
        render_pass: vk::RenderPass,
        extent: vk::Extent2D,
        count: &mut Counters,
    ) -> ffi::Result<vk::Framebuffer> {
        let cached = match self.live.framebuffers.get_key_value(&key) {
            Some((key, fb)) => {
                self.pending.used.1.push(key.clone());
                Some(fb)
            }
            None => self.pending.framebuffers.get(&key),
        };
        let info = vk::FramebufferCreateInfo::default()
            .render_pass(render_pass)
            .width(extent.width)
            .height(extent.height)
            .layers(1);
        if let Some(fb) = cached {
            #[cfg(test)]
            if cx.trace.borrow().seed == crate::trace::Seed::ObjectPerPass {
                drop(cx.framebuffer(&info.attachments(&attachments))?);
                count.framebuffers(1);
            }
            return Ok(fb.0.raw);
        }
        let fb = cx.framebuffer(&info.attachments(&attachments))?;
        let raw = fb.raw;
        let key = Rc::new(key);
        for &view in key.iter().flatten() {
            self.pending
                .by_view
                .entry(view)
                .or_default()
                .insert(key.clone());
        }
        self.pending.framebuffers.insert(key, (fb, 0));
        count.framebuffers(1);
        Ok(raw)
    }
}
