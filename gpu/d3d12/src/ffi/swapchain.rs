//! Swap chains of a context's queue, and their double for a session without desktop
//! composition. The unsafe blocks here keep the FFI module's rules (LLP 1187 D7).
#![allow(unsafe_code)]

use super::*;

impl Context {
    /// A composition swap chain on this queue: flip model, three buffers, its frame latency
    /// bounded by a waitable object, which acquisition waits on.
    pub fn swapchain(&self, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Swapchain> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: SWAP_BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: SWAP_FLAGS.0 as u32,
            ..Default::default()
        };
        #[cfg(test)]
        if SWAPCHAIN_DOUBLE.with(std::cell::Cell::get) {
            return self.double(width, height, format);
        }
        // SAFETY: The factory call takes a complete description and this context's live
        // queue; the swap chain holds the queue for its lifetime, and the waitable handle
        // it returns is closed when the swap chain is dropped.
        let (raw, waitable) = unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let raw: IDXGISwapChain3 = factory
                .CreateSwapChainForComposition(&self.queue, &desc, None)?
                .cast()?;
            raw.SetMaximumFrameLatency(SWAP_BUFFERS - 1)?;
            let waitable = raw.GetFrameLatencyWaitableObject();
            (raw, waitable)
        };
        let mut chain = Swapchain {
            chain: Chain::Dxgi { raw, waitable },
            buffers: vec![],
            #[cfg(test)]
            format,
            #[cfg(test)]
            attempts: Default::default(),
        };
        chain.fetch()?;
        Ok(chain)
    }

    /// The swap chain double: back buffers that are committed textures of the description,
    /// in the present state, rotated at each present.
    #[cfg(test)]
    fn double(&self, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Swapchain> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: width.into(),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let buffers = (0..SWAP_BUFFERS)
            .map(|_| Ok(self.texture(&desc, D3D12_RESOURCE_STATE_PRESENT)?.raw))
            .collect::<Result<_>>()?;
        Ok(Swapchain {
            chain: Chain::Double {
                current: Default::default(),
                free: std::cell::Cell::new(SWAP_BUFFERS - 1),
            },
            buffers,
            format,
            attempts: Default::default(),
        })
    }
}

pub(super) const SWAP_BUFFERS: u32 = 3;
const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

#[cfg(test)]
thread_local! {
    /// A boundary double for a session without desktop composition, where no flip-model
    /// swap chain can be made: the swap chains this thread makes are doubles.
    pub static SWAPCHAIN_DOUBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A swap chain of one context's queue and the back buffers it holds.
pub(crate) struct Swapchain {
    pub(super) chain: Chain,
    pub buffers: Vec<ID3D12Resource>,
    #[cfg(test)]
    format: DXGI_FORMAT,
    /// Acquisitions attempted.
    #[cfg(test)]
    pub attempts: std::cell::Cell<u32>,
}

pub(super) enum Chain {
    Dxgi {
        raw: IDXGISwapChain3,
        waitable: HANDLE,
    },
    /// The double: the index of the current back buffer, and the count of the frame-latency
    /// object, which a present returns at once, as a compositor that shows every frame does.
    #[cfg(test)]
    Double {
        current: std::cell::Cell<usize>,
        free: std::cell::Cell<u32>,
    },
}

impl Swapchain {
    fn dxgi(&self) -> Option<&IDXGISwapChain3> {
        match &self.chain {
            Chain::Dxgi { raw, .. } => Some(raw),
            #[cfg(test)]
            Chain::Double { .. } => None,
        }
    }

    fn fetch(&mut self) -> Result<()> {
        let Some(raw) = self.dxgi().cloned() else {
            return Ok(());
        };
        // SAFETY: Each index is below the swap chain's buffer count.
        self.buffers = unsafe {
            (0..SWAP_BUFFERS)
                .map(|i| raw.GetBuffer::<ID3D12Resource>(i))
                .collect::<Result<_>>()?
        };
        Ok(())
    }

    /// The back buffer the next frame draws into.
    pub fn current(&self) -> &ID3D12Resource {
        let index = match &self.chain {
            // SAFETY: A query of the live swap chain.
            Chain::Dxgi { raw, .. } => (unsafe { raw.GetCurrentBackBufferIndex() }) as usize,
            #[cfg(test)]
            Chain::Double { current, .. } => current.get(),
        };
        &self.buffers[index]
    }

    /// Waits up to `ms` for the swap chain to take another frame: its latency object is
    /// signalled once for each frame it can queue.
    pub fn acquire(&self, ms: u32) -> bool {
        #[cfg(test)]
        self.attempts.set(self.attempts.get() + 1);
        match &self.chain {
            // SAFETY: The waitable handle belongs to this swap chain, which is alive.
            Chain::Dxgi { waitable, .. } => unsafe {
                WaitForSingleObject(*waitable, ms) == WAIT_OBJECT_0
            },
            #[cfg(test)]
            Chain::Double { free, .. } => {
                let taken = free.get() > 0;
                free.set(free.get().saturating_sub(1));
                taken
            }
        }
    }

    /// Resizes the buffers. The caller holds no list that may still use them: every
    /// submission that presented this swap chain has completed. A resize the swap chain
    /// refuses leaves its buffers as they were, and they are fetched again; the buffers are
    /// empty only if that fetch fails too.
    pub fn resize(&mut self, cx: &Context, width: u32, height: u32) -> Result<()> {
        let _ = cx;
        #[cfg(test)]
        let fails = cx.resize_fails.get() || cx.failing(Call::Resize);
        #[cfg(test)]
        if let Chain::Double { free, .. } = &self.chain {
            if fails {
                return Err(Error::from(windows::Win32::Foundation::E_FAIL));
            }
            let free = free.get();
            *self = cx.double(width, height, self.format)?;
            if let Chain::Double { free: count, .. } = &self.chain {
                count.set(free);
            }
            return Ok(());
        }
        let Some(raw) = self.dxgi().cloned() else {
            return Ok(());
        };
        self.buffers.clear();
        #[cfg(test)]
        let ready = match fails {
            true => Err(Error::from(windows::Win32::Foundation::E_FAIL)),
            false => Ok(()),
        };
        #[cfg(not(test))]
        let ready = Ok(());
        let resized = ready.and_then(|()| {
            // SAFETY: No reference to a back buffer is held (cleared above) and the GPU has
            // finished with them (the caller's contract).
            unsafe { raw.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, SWAP_FLAGS) }
        });
        let fetched = self.fetch();
        resized.and(fetched)
    }

    /// The swap chain, for a host to set as a composition visual's content; the double has
    /// none.
    pub fn handle(&self) -> Option<IDXGISwapChain1> {
        match &self.chain {
            Chain::Dxgi { raw, .. } => {
                let chain: &IDXGISwapChain1 = raw;
                Some(chain.clone())
            }
            #[cfg(test)]
            Chain::Double { .. } => None,
        }
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        match &self.chain {
            // SAFETY: The handle was returned by this swap chain and is not waited on after
            // this.
            Chain::Dxgi { waitable, .. } => unsafe {
                let _ = CloseHandle(*waitable);
            },
            #[cfg(test)]
            Chain::Double { .. } => {}
        }
    }
}
