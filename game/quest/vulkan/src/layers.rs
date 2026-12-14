//! Mono swapchains share the projection's queue submission and teardown.
use super::{log, vk, xr};
#[cfg(feature = "optimized")]
use ash::vk::Handle as _;
use exact_game_xr::PageLayer;
#[cfg(feature = "optimized")]
use exact_gpu_device::Rect;
use exact_gpu_device::{Handle, Texture};
#[cfg(feature = "optimized")]
pub(crate) use exact_gpu_vulkan::ImageCrop;
#[cfg(not(feature = "optimized"))]
pub(crate) type ImageCrop = std::convert::Infallible;

type Page = PageLayer<Handle<Texture>>;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_IMAGES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Content(Handle<Texture>, u64, [i32; 4]);

struct Image {
    chain: xr::Swapchain<xr::Vulkan>,
    #[cfg(feature = "optimized")]
    images: Vec<vk::Image>,
    size: [i32; 2],
    last: Option<Content>,
}

impl Image {
    fn new(session: &xr::Session<xr::Vulkan>, size: [i32; 2]) -> Result<Self> {
        let chain = session.create_swapchain(&xr::SwapchainCreateInfo {
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT
                | xr::SwapchainUsageFlags::SAMPLED
                | xr::SwapchainUsageFlags::TRANSFER_DST,
            format: vk::Format::R8G8B8A8_SRGB.as_raw() as _,
            sample_count: 1,
            width: size[0] as _,
            height: size[1] as _,
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        })?;
        #[cfg(feature = "optimized")]
        let images = chain
            .enumerate_images()?
            .into_iter()
            .map(vk::Image::from_raw)
            .collect();
        log(false, &format!("Vulkan quad {}x{}", size[0], size[1]));
        Ok(Self {
            chain,
            #[cfg(feature = "optimized")]
            images,
            size,
            last: None,
        })
    }
}

fn valid(page: &Page) -> bool {
    let [x, y, w, h] = page.rect;
    let p = page.panel;
    let t = p.pose.position;
    let q = p.pose.rotation;
    x >= 0
        && y >= 0
        && w > 0
        && h > 0
        && x.checked_add(w).is_some()
        && y.checked_add(h).is_some()
        && [p.size.x, p.size.y]
            .into_iter()
            .all(|v| v.is_finite() && v > 0.)
        && [t.x, t.y, t.z].into_iter().all(f32::is_finite)
        && (q.length() - 1.).abs() < 0.01
}

fn content(p: &Page) -> Content {
    Content(p.texture, p.revision, p.rect)
}

fn select(
    active: &[(usize, Page)],
    images: impl Iterator<Item = ([i32; 2], Option<Content>)>,
    page: &Page,
) -> Option<usize> {
    let key = content(page);
    let [_, _, w, h] = page.rect;
    if let Some((i, _)) = active.iter().find(|(_, p)| content(p) == key) {
        return Some(*i);
    }
    images
        .enumerate()
        .filter(|(i, (size, _))| *size == [w, h] && !active.iter().any(|(slot, _)| slot == i))
        .min_by_key(|(_, (_, last))| *last != Some(key))
        .map(|(i, _)| i)
}

#[derive(Default)]
pub(crate) struct Pool {
    limit: usize,
    images: Vec<Image>,
    active: Vec<(usize, Page)>,
    previous: usize,
    copies: u64,
    frames: u64,
    recycle: bool,
}

// Repeated poses share one image. Refuse an impossible batch before
// allocating anything so that it cannot force a drain on every frame.
fn fits(pages: &[Page]) -> bool {
    let mut keys = [None; MAX_IMAGES];
    let mut used = 0;
    for page in pages {
        let key = Some(content(page));
        if !keys[..used].contains(&key) {
            if used == MAX_IMAGES {
                return false;
            }
            keys[used] = key;
            used += 1;
        }
    }
    true
}

impl Pool {
    pub(crate) fn reclaim(&mut self, drain: impl FnOnce() -> Result<()>) -> Result<()> {
        if self.recycle {
            drain()?;
            self.images.clear();
            self.recycle = false;
        }
        Ok(())
    }

    pub(crate) fn new(limit: u32) -> Self {
        Self {
            limit: limit.saturating_sub(1) as usize,
            ..Self::default()
        }
    }
    pub(crate) fn begin<'a>(&'a mut self, session: &'a xr::Session<xr::Vulkan>) -> Layers<'a> {
        self.active.clear();
        Layers {
            pool: self,
            session,
        }
    }

    fn prepare(&mut self, session: &xr::Session<xr::Vulkan>, pages: &[Page]) -> Result<bool> {
        if !self.active.is_empty()
            || pages.is_empty()
            || pages.len() > self.limit
            || !pages.iter().all(valid)
            || !fits(pages)
        {
            return Ok(false);
        }
        for &page in pages {
            let [_, _, w, h] = page.rect;
            let size = [w, h];
            // Identical crops can be posed more than once in the same frame.
            let available = select(
                &self.active,
                self.images.iter().map(|image| (image.size, image.last)),
                &page,
            );
            let slot = if let Some(i) = available {
                i
            } else {
                if self.images.len() == MAX_IMAGES {
                    // Fallback for this frame. After end_frame, drain once
                    // before dropping images referenced by previous submissions.
                    self.recycle = true;
                    log(
                        false,
                        "Vulkan quad size pool full, recycling after submission",
                    );
                    self.active.clear();
                    return Ok(false);
                }
                self.images.push(Image::new(session, size)?);
                self.images.len() - 1
            };
            self.active.push((slot, page));
        }
        Ok(true)
    }

    pub(crate) fn disable(&mut self, reason: impl std::fmt::Display) {
        log(
            true,
            &format!("Vulkan quad fallback to scene panels: {reason}"),
        );
        self.active.clear();
        self.limit = 0;
        // The session guard holds the swapchains until the queue drains.
    }

    #[cfg(not(feature = "optimized"))]
    pub(crate) fn draw(&mut self, submit: impl FnOnce(&[ImageCrop]) -> Result<()>) -> Result<()> {
        if !self.active.is_empty() {
            return Err("image crops require the optimized Vulkan host".into());
        }
        submit(&[])
    }

    #[cfg(feature = "optimized")]
    pub(crate) fn draw(&mut self, submit: impl FnOnce(&[ImageCrop]) -> Result<()>) -> Result<()> {
        if self.active.is_empty() {
            return submit(&[]);
        }
        let mut acquired = Vec::new();
        let mut crops = Vec::new();
        let result = (|| -> Result<()> {
            for &(slot, page) in &self.active {
                let image = &mut self.images[slot];
                if image.last == Some(content(&page)) || acquired.iter().any(|&(i, _)| i == slot) {
                    continue;
                }
                let index = image.chain.acquire_image()? as usize;
                image.chain.wait_image(xr::Duration::INFINITE)?;
                acquired.push((slot, content(&page)));
                let [x, y, w, h] = page.rect;
                crops.push(ImageCrop {
                    source: page.texture,
                    region: Rect {
                        x: x as _,
                        y: y as _,
                        width: w as _,
                        height: h as _,
                    },
                    destination: *image.images.get(index).ok_or("invalid quad image index")?,
                });
            }
            submit(&crops)
        })();
        let mut released = Ok(());
        for (slot, key) in acquired {
            let image = &mut self.images[slot];
            match image.chain.release_image() {
                Err(e) => released = Err(e),
                Ok(()) if result.is_ok() => image.last = Some(key),
                Ok(()) => {}
            }
        }
        result?;
        released?;
        self.copies += crops.len() as u64;
        Ok(())
    }

    pub(crate) fn submitted(&mut self) {
        let count = self.active.len();
        if count != self.previous || (count > 0 && self.frames.is_multiple_of(900)) {
            log(
                false,
                &format!(
                    "Vulkan quads submitted count={count} copies={}",
                    self.copies
                ),
            );
            self.previous = count;
        }
        self.frames += 1;
    }
    pub(crate) fn quads<'a>(
        &'a self,
        space: &'a xr::Space,
    ) -> Vec<(bool, xr::CompositionLayerQuad<'a, xr::Vulkan>)> {
        self.active
            .iter()
            .map(|&(slot, page)| {
                let image = &self.images[slot];
                let [width, height] = image.size;
                let panel = page.panel;
                let t = panel.pose.position;
                let q = panel.pose.rotation.normalize();
                let quad = xr::CompositionLayerQuad::new()
                    .space(space)
                    .eye_visibility(xr::EyeVisibility::BOTH)
                    .layer_flags(if page.opaque {
                        xr::CompositionLayerFlags::EMPTY
                    } else {
                        xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                            | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA
                    })
                    .pose(xr::Posef {
                        position: xr::Vector3f {
                            x: t.x,
                            y: t.y,
                            z: t.z,
                        },
                        orientation: xr::Quaternionf {
                            x: q.x,
                            y: q.y,
                            z: q.z,
                            w: q.w,
                        },
                    })
                    .size(xr::Extent2Df {
                        width: panel.size.x,
                        height: panel.size.y,
                    })
                    .sub_image(
                        xr::SwapchainSubImage::new()
                            .swapchain(&image.chain)
                            .image_rect(xr::Rect2Di {
                                offset: xr::Offset2Di { x: 0, y: 0 },
                                extent: xr::Extent2Di { width, height },
                            }),
                    );
                (page.under, quad)
            })
            .collect()
    }
}

/// Compositor images for one predicted stereo pair.
pub struct Layers<'a> {
    pool: &'a mut Pool,
    session: &'a xr::Session<xr::Vulkan>,
}

impl Layers<'_> {
    /// Call once, before constructing the projection. A true result commits
    /// all panels for this frame. Draw transparent depth-writing openings
    /// for underlays. On false keep the textured surfaces in the scene.
    /// Sources are live single-sample RGBA8 sRGB COPY_SRC textures. Each
    /// crop must lie within its texture. Change revision when pixels change.
    /// As required by the device command contract, give replacement textures
    /// a fresh index. A cached revision never authorizes using a retired handle.
    /// Texture indices are permanently retired on destruction within a
    /// device generation. Supply a fresh handle for a replacement texture.
    pub fn prepare(&mut self, pages: &[PageLayer<Handle<Texture>>]) -> bool {
        match self.pool.prepare(self.session, pages) {
            Ok(active) => active,
            Err(e) => {
                self.pool.disable(e);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_xr::Panel;
    fn page() -> Page {
        Page {
            panel: Panel {
                pose: Default::default(),
                size: exact_game_core::math::Vec2::new(0.6, 0.2),
            },
            texture: Handle::new(2, 1),
            revision: 7,
            rect: [12, 34, 60, 20],
            under: true,
            opaque: true,
        }
    }

    #[test]
    fn seeded_overflow_and_failed_drain() {
        let mut pages = vec![page(); MAX_IMAGES + 1];
        assert!(fits(&pages));
        for (n, page) in pages.iter_mut().enumerate() {
            page.revision = n as u64;
        }
        assert!(!fits(&pages));
        assert!(fits(&pages[..MAX_IMAGES]));
        let mut pool = Pool {
            recycle: true,
            ..Default::default()
        };
        assert!(pool.reclaim(|| Err("lost".into())).is_err());
        assert!(pool.recycle);
        pool.reclaim(|| Ok(())).unwrap();
        pool.reclaim(|| panic!("unexpected second drain")).unwrap();
    }

    #[test]
    fn movement_reuses_pixels_but_content_and_crop_changes_do_not() {
        let p = page();
        let mut moved = p;
        moved.panel.pose.position.x = 0.4;
        let images = || [([60, 20], None), ([60, 20], Some(content(&p)))].into_iter();
        assert_eq!(select(&[], images(), &moved), Some(1));
        let active = [(1, p)];
        assert_eq!(select(&active, images(), &moved), Some(1));
        for changed in [
            Page { revision: 8, ..p },
            Page {
                rect: [13, 34, 60, 20],
                ..p
            },
            Page {
                texture: Handle::new(2, 2),
                ..p
            },
            Page {
                texture: Handle::new(3, 1),
                ..p
            },
        ] {
            assert_eq!(select(&active, images(), &changed), Some(0));
        }
        assert_eq!(
            select(
                &active,
                images(),
                &Page {
                    rect: [0, 0, 20, 60],
                    ..p
                }
            ),
            None
        );
    }
    #[test]
    fn reserve_projection_and_refuse_invalid_panels() {
        assert_eq!(Pool::new(0).limit, 0);
        assert_eq!(Pool::new(2).limit, 1);
        let mut p = page();
        assert!(valid(&p));
        for rect in [[-1, 0, 4, 4], [0, 0, 0, 4], [0, i32::MAX, 4, 1]] {
            assert!(!valid(&Page { rect, ..p }));
        }
        p.panel.pose.rotation.w = 0.;
        assert!(!valid(&p));
        p = page();
        p.panel.size.y = f32::NAN;
        assert!(!valid(&p));
    }
}
