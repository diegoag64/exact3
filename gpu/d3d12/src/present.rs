//! Surfaces presented through composition swap chains (LLP 1187 D4.2, §10).
//!
//! A surface is a flip-model swap chain made for composition on the device's queue; a host
//! sets it as a composition visual's content. A frame that presents a surface first acquires
//! it: it waits, a bounded time, on the swap chain's frame-latency object, which is signalled
//! once for each frame the swap chain can queue. An acquired surface's current back buffer
//! takes a copy of the presented texture, moves back to the present state as the list's last
//! barrier, and is presented once after the list executes, before the frame's fence signal.
//! A surface not acquired in time, or whose present reports it occluded, is answered with
//! `PresentSkipped`; the frame's other work commits. A Direct3D 12 swap chain does not go out
//! of date: the host resizes it, which waits for every submission that presented it.
use crate::{D3d12Device, ffi};
use exact_gpu_device::*;
use std::collections::BTreeSet;
use windows::Win32::Graphics::{
    Direct3D12::ID3D12Resource,
    Dxgi::{Common::*, *},
};

/// `DXGI_STATUS_OCCLUDED`: the present succeeded and nothing of it is shown.
pub(crate) const OCCLUDED: windows::core::HRESULT = windows::core::HRESULT(0x087A_0001);

/// How long acquisition waits for a swap chain to take another frame: several display
/// periods at any rate a display runs.
pub(crate) const ACQUIRE_MS: u32 = 100;

#[cfg(test)]
thread_local! {
    /// The identities of the surfaces this thread released, in order.
    pub static RELEASED: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
impl Drop for Surface {
    fn drop(&mut self) {
        RELEASED.with(|r| r.borrow_mut().push(self.id));
    }
}

pub(crate) struct Surface {
    pub chain: ffi::Swapchain,
    pub format: Format,
    pub size: Size,
    /// The fence value of the last submission that presented it.
    pub last: u64,
    #[cfg(test)]
    pub id: u32,
    /// Acquisitions no present followed, because the frame's recording failed after them.
    /// Each left the frame-latency object one count short, so the next acquisition takes
    /// the frame without waiting.
    pub owed: u32,
}

impl D3d12Device {
    /// Attaches `surface`: a composition swap chain of `size`, in `Rgba8Unorm` or
    /// `Bgra8Unorm`. A frame presents to it a texture of that format and size.
    pub fn attach_surface(
        &mut self,
        surface: SurfaceId,
        size: Size,
        format: Format,
    ) -> Result<(), String> {
        self.live()?;
        extent(size)?;
        if self.surfaces.contains_key(&surface.0) {
            return Err(format!(
                "surface {} is already attached; fix: detach it first",
                surface.0
            ));
        }
        let native = surface_format(format)?;
        let chain = self
            .cx()
            .swapchain(size.width, size.height, native)
            .map_err(|e| {
                ffi::failure(
                    "swap chain; fix: attach from a session with desktop composition",
                    &e,
                )
            })?;
        self.surfaces.insert(
            surface.0,
            Surface {
                chain,
                format,
                size,
                last: 0,
                owed: 0,
                #[cfg(test)]
                id: surface.0,
            },
        );
        self.table.attach(surface);
        Ok(())
    }

    /// Resizes an attached surface's buffers, once every submission that presented it has
    /// completed.
    pub fn resize_surface(&mut self, surface: SurfaceId, size: Size) -> Result<(), String> {
        extent(size)?;
        self.settled(surface)?;
        let cx = self.cx.clone().expect(crate::OPEN);
        let s = self.surfaces.get_mut(&surface.0).expect("settled surface");
        if let Err(e) = s.chain.resize(&cx, size.width, size.height) {
            let mut reason = ffi::failure("swap chain resize", &e);
            if s.chain.buffers.is_empty() {
                self.surfaces.remove(&surface.0);
                self.table.detach(surface);
                reason.push_str("; its buffers could not be fetched again, so it is detached; fix: attach it again");
            } else {
                reason.push_str("; the surface keeps its buffers and size; fix: resize to a size the swap chain takes");
            }
            return Err(reason);
        }
        s.size = size;
        Ok(())
    }

    /// Detaches a surface and releases its swap chain, once every submission that presented
    /// it has completed.
    pub fn detach_surface(&mut self, surface: SurfaceId) -> Result<(), String> {
        self.settled(surface)?;
        self.surfaces.remove(&surface.0);
        self.table.detach(surface);
        Ok(())
    }

    /// An attached surface's swap chain, for a host to set as a composition visual's content.
    pub fn swapchain(&self, surface: SurfaceId) -> Option<IDXGISwapChain1> {
        self.surfaces.get(&surface.0).and_then(|s| s.chain.handle())
    }

    fn live(&self) -> Result<(), String> {
        if self.lost {
            return Err("Direct3D 12 device lost; fix: recover the device, which releases its surfaces, then attach again".into());
        }
        Ok(())
    }

    /// Waits until every submission that presented `surface` has completed.
    fn settled(&mut self, surface: SurfaceId) -> Result<(), String> {
        self.live()?;
        #[cfg(test)]
        if self.seed == crate::tests::Seed::DetachUnwaited {
            return Ok(());
        }
        let last = self
            .surfaces
            .get(&surface.0)
            .ok_or(format!(
                "surface {} is not attached; fix: attach it first",
                surface.0
            ))?
            .last;
        #[cfg(test)]
        let last = match self.seed {
            crate::tests::Seed::DetachWaitsForZero => 0,
            _ => last,
        };
        if !self.reached(last)? {
            return Err(
                "Direct3D 12 completion timed out; fix: recover the device, which releases its surfaces"
                    .into(),
            );
        }
        // A removed device's fence reads as reached; settling finds the removal.
        self.settle();
        self.live()
    }

    /// The surfaces `frame` presents that take a frame within the acquisition wait.
    pub(crate) fn acquire(&mut self, frame: &Frame) -> BTreeSet<u32> {
        let (mut out, mut tried) = (BTreeSet::new(), BTreeSet::new());
        for c in &frame.commands {
            if let Command::Present {
                target: PresentTarget::Surface { surface, .. },
            } = c
                && tried.insert(surface.0)
            {
                #[cfg(test)]
                let unavailable = self.cx().failing(ffi::Call::Acquire);
                #[cfg(not(test))]
                let unavailable = false;
                let s = self.surfaces.get_mut(&surface.0).expect("attached surface");
                if s.owed > 0 {
                    s.owed -= 1;
                    out.insert(surface.0);
                } else if !unavailable && s.chain.acquire(ACQUIRE_MS) {
                    out.insert(surface.0);
                }
            }
        }
        out
    }

    /// Records that the surfaces acquired for a frame whose recording failed were not
    /// presented.
    pub(crate) fn unpresented(&mut self, acquired: &BTreeSet<u32>) {
        #[cfg(test)]
        if matches!(
            self.seed,
            crate::tests::Seed::ForgetAcquisition | crate::tests::Seed::ForgetCredits
        ) {
            return;
        }
        for s in acquired {
            self.surfaces.get_mut(s).expect("acquired surface").owed += 1;
        }
    }

    pub(crate) fn back_buffer(&self, surface: u32) -> ID3D12Resource {
        self.surfaces[&surface].chain.current().clone()
    }
}

/// A surface's size: positive, and within the runtime's texture limit.
fn extent(size: Size) -> Result<(), String> {
    let side = 1..=windows::Win32::Graphics::Direct3D12::D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION;
    if side.contains(&size.width) && side.contains(&size.height) {
        Ok(())
    } else {
        Err(format!(
            "Direct3D 12 surface size {} x {}; fix: use 1 to 16,384 pixels a side",
            size.width, size.height
        ))
    }
}

/// The swap chain format of a surface attached in `format`.
pub(crate) fn surface_format(format: Format) -> Result<DXGI_FORMAT, String> {
    match format {
        Format::Rgba8Unorm => Ok(DXGI_FORMAT_R8G8B8A8_UNORM),
        Format::Bgra8Unorm => Ok(DXGI_FORMAT_B8G8R8A8_UNORM),
        _ => Err(format!(
            "Direct3D 12 surface format {format:?}; fix: attach a surface in Rgba8Unorm or Bgra8Unorm"
        )),
    }
}
