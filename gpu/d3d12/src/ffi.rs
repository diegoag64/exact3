//! Direct3D 12 calls. Every object belongs to one device, its direct queue and the session's
//! GPU thread. A safety comment names the invariant each block relies on: interface pointers
//! are the `windows` crate's reference-counted wrappers, so an object lives while a Rust
//! value holds it; what the GPU may still read is held by the executor until the fence value
//! of the last submission that used it is reached (LLP 1187 D2).
#![allow(unsafe_code)]

use std::mem::ManuallyDrop;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, RECT, WAIT_OBJECT_0},
        Graphics::{
            Direct3D::{D3D_FEATURE_LEVEL_12_0, D3D_PRIMITIVE_TOPOLOGY, ID3DBlob},
            Direct3D12::*,
            Dxgi::{Common::*, *},
        },
        System::Threading::{CreateEventW, WaitForSingleObject},
    },
    core::{Interface, PCWSTR},
};

#[cfg(test)]
mod doubles;
mod swapchain;
#[cfg(test)]
pub(crate) use doubles::Call;
use swapchain::Chain;
#[cfg(test)]
use swapchain::SWAP_BUFFERS;
#[cfg(test)]
pub(crate) use swapchain::SWAPCHAIN_DOUBLE;
pub(crate) use swapchain::Swapchain;

pub(crate) type Result<T> = windows::core::Result<T>;
pub(crate) use windows::core::Error;

/// How the device is opened: the debug layer, its GPU-based validation, and whether an error
/// or corruption message stops the process at the call that caused it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugLayer {
    pub layer: bool,
    pub gpu_validation: bool,
    pub break_on_error: bool,
}

/// One device, its direct queue, its completion fence and its descriptor heaps.
pub(crate) struct Context {
    pub device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    event: HANDLE,
    info: Option<ID3D12InfoQueue>,
    /// The debug layer's report of its own configuration at device creation.
    pub startup: Vec<String>,
    /// Each queried format's support flags and whether it renders at four samples.
    formats: std::collections::BTreeMap<i32, (i32, bool)>,
    /// The device's resource binding tier: 1, 2 or 3.
    pub binding_tier: i32,
    /// Boundary doubles: queue signals fail; a wait for this value or a later one times out
    /// without waiting; each present takes the next status queued here, an error in place of
    /// the present (no flip is queued) and a success code after it; swap chain resizes fail;
    /// and the presents made are counted.
    #[cfg(test)]
    pub fail_signal: std::cell::Cell<bool>,
    #[cfg(test)]
    pub wait_times_out: std::cell::Cell<Option<u64>>,
    #[cfg(test)]
    pub present_status: std::cell::RefCell<std::collections::VecDeque<windows::core::HRESULT>>,
    #[cfg(test)]
    pub resize_fails: std::cell::Cell<bool>,
    #[cfg(test)]
    pub presents: std::cell::Cell<u32>,
    #[cfg(test)]
    pub failure: doubles::Failure,
    #[cfg(test)]
    held: std::cell::Cell<Option<u64>>,
    pub vendor: u32,
    pub device_id: u32,
    pub name: String,
    pub views: Heap,
    pub samplers: Heap,
    pub rtv: Heap,
    pub dsv: Heap,
}

#[cfg(test)]
thread_local! {
    /// A boundary double: the resource binding tier the devices this thread opens report.
    pub static REPORTED_TIER: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// What a submission's queue calls returned once its list executed: each present's status,
/// in order, and the fence signal's result.
pub(crate) struct Submitted {
    pub statuses: Vec<windows::core::HRESULT>,
    pub signal: Result<()>,
}

/// A descriptor heap; slots are assigned by the executor's allocator.
pub(crate) struct Heap {
    raw: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    pub capacity: u32,
}

impl Heap {
    pub fn cpu(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + (slot * self.step) as usize,
        }
    }
    pub fn gpu(&self, slot: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: self.gpu + u64::from(slot * self.step),
        }
    }
}

/// A committed resource and its GPU virtual address (zero for a texture).
pub(crate) struct Resource {
    pub raw: ID3D12Resource,
    pub va: u64,
    /// The CPU address of a persistently mapped upload buffer.
    mapped: *mut u8,
    pub size: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Memory {
    Device,
    Upload,
    Readback,
}

/// A failure the executor reports: a refusal reason, and whether the device was removed.
pub(crate) fn failure(what: &str, error: &Error) -> String {
    format!("Direct3D 12 {what}: {error}")
}

/// The formats the executor makes views of, queried at opening.
const FORMATS: [DXGI_FORMAT; 8] = [
    DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_D32_FLOAT,
    DXGI_FORMAT_R32_FLOAT,
    DXGI_FORMAT_R8_UNORM,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
];

fn fail(what: &'static str) -> impl Fn(Error) -> String {
    move |e| failure(what, &e)
}

pub(crate) fn removed(error: &Error) -> bool {
    [
        DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET,
        DXGI_ERROR_DEVICE_HUNG,
    ]
    .contains(&error.code())
}

/// Borrows an interface into a descriptor field without taking a reference; the caller keeps
/// the object alive for the call that reads the descriptor.
fn borrowed<T: Interface>(value: &T) -> ManuallyDrop<Option<T>> {
    // SAFETY: `Option<T>` of a COM interface has the layout of its non-null pointer, and the
    // copy is never dropped, so the reference count is unchanged.
    unsafe { std::mem::transmute_copy(value) }
}

impl Context {
    pub fn open(debug: DebugLayer) -> std::result::Result<Self, String> {
        if debug.layer {
            let mut layer: Option<ID3D12Debug> = None;
            // SAFETY: A process-wide query with a valid out pointer, before the device exists.
            unsafe { D3D12GetDebugInterface(&mut layer) }.map_err(|e| {
                failure("debug layer", &e)
                    + "; fix: install the Graphics Tools optional feature for the debug layer"
            })?;
            let layer = layer.ok_or("Direct3D 12 debug layer missing")?;
            // SAFETY: The debug interface is live; enabling it precedes device creation.
            unsafe {
                layer.EnableDebugLayer();
                if debug.gpu_validation {
                    layer
                        .cast::<ID3D12Debug1>()
                        .map_err(fail("GPU-based validation"))?
                        .SetEnableGPUBasedValidation(true);
                }
            }
        }
        // SAFETY: Factory creation and adapter enumeration take only out values.
        let (adapter, desc) = unsafe {
            let factory: IDXGIFactory6 =
                CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(fail("DXGI factory"))?;
            let adapter: IDXGIAdapter1 = factory
                .EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)
                .map_err(fail("adapter"))?;
            let desc = adapter.GetDesc1().map_err(fail("adapter description"))?;
            (adapter, desc)
        };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            return Err("no hardware Direct3D 12 adapter; fix: install a GPU driver".into());
        }
        let name = String::from_utf16_lossy(&desc.Description)
            .trim_end_matches('\0')
            .to_string();
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: The adapter is live and the out pointer is valid.
        unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device) }
            .map_err(fail("device; fix: use a feature level 12.0 GPU"))?;
        let device = device.ok_or("Direct3D 12 device missing")?;
        let info = if debug.layer {
            let info: ID3D12InfoQueue = device.cast().map_err(fail("info queue"))?;
            // SAFETY: The info queue belongs to the live device.
            unsafe {
                info.SetBreakOnSeverity(D3D12_MESSAGE_SEVERITY_CORRUPTION, debug.break_on_error)
                    .map_err(fail("break on corruption"))?;
                info.SetBreakOnSeverity(D3D12_MESSAGE_SEVERITY_ERROR, debug.break_on_error)
                    .map_err(fail("break on error"))?;
                // Two reports join the layer's own default filter, which stores every message
                // but those of information severity: a clear whose colour differs from the
                // creation hint is reported as slower, with the same result, and the executor
                // cannot know each clear's colour when it makes the texture.
                let mut ids = [
                    D3D12_MESSAGE_ID_CLEARRENDERTARGETVIEW_MISMATCHINGCLEARVALUE,
                    D3D12_MESSAGE_ID_CLEARDEPTHSTENCILVIEW_MISMATCHINGCLEARVALUE,
                ];
                let filter = D3D12_INFO_QUEUE_FILTER {
                    DenyList: D3D12_INFO_QUEUE_FILTER_DESC {
                        NumIDs: ids.len() as u32,
                        pIDList: ids.as_mut_ptr(),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                info.AddStorageFilterEntries(&filter)
                    .map_err(fail("message filter"))?;
            }
            Some(info)
        } else {
            None
        };
        // SAFETY: Each call creates an object of the live device from a complete description.
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .map_err(fail("queue"))?;
            let fence: ID3D12Fence = device
                .CreateFence(0, D3D12_FENCE_FLAG_NONE)
                .map_err(fail("fence"))?;
            let event = CreateEventW(None, false, false, PCWSTR::null()).map_err(fail("event"))?;
            let heap = |kind, capacity, visible: bool| -> std::result::Result<Heap, String> {
                let raw: ID3D12DescriptorHeap = device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: kind,
                        NumDescriptors: capacity,
                        Flags: if visible {
                            D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE
                        } else {
                            D3D12_DESCRIPTOR_HEAP_FLAG_NONE
                        },
                        NodeMask: 0,
                    })
                    .map_err(fail("descriptor heap"))?;
                Ok(Heap {
                    cpu: raw.GetCPUDescriptorHandleForHeapStart().ptr,
                    gpu: if visible {
                        raw.GetGPUDescriptorHandleForHeapStart().ptr
                    } else {
                        0
                    },
                    step: device.GetDescriptorHandleIncrementSize(kind),
                    raw,
                    capacity,
                })
            };
            let mut cx = Self {
                views: heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 16_384, true)?,
                samplers: heap(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, 2_048, true)?,
                rtv: heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1_024, false)?,
                dsv: heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 256, false)?,
                device,
                queue,
                fence,
                event,
                info,
                startup: vec![],
                formats: Default::default(),
                binding_tier: 0,
                #[cfg(test)]
                fail_signal: Default::default(),
                #[cfg(test)]
                wait_times_out: Default::default(),
                #[cfg(test)]
                present_status: Default::default(),
                #[cfg(test)]
                resize_fails: Default::default(),
                #[cfg(test)]
                presents: Default::default(),
                #[cfg(test)]
                failure: Default::default(),
                #[cfg(test)]
                held: Default::default(),
                vendor: desc.VendorId,
                device_id: desc.DeviceId,
                name,
            };
            // Only the configuration report precedes the first call the executor makes.
            cx.startup = cx.messages();
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
            // SAFETY: The query writes the one structure it is given, of the size given.
            cx.device
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS,
                    (&raw mut options).cast(),
                    size_of_val(&options) as u32,
                )
                .map_err(fail("device options"))?;
            cx.binding_tier = options.ResourceBindingTier.0;
            #[cfg(test)]
            if let Some(tier) = REPORTED_TIER.with(std::cell::Cell::get) {
                cx.binding_tier = tier;
            }
            for format in FORMATS {
                let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
                    Format: format,
                    ..Default::default()
                };
                let mut four = D3D12_FEATURE_DATA_MULTISAMPLE_QUALITY_LEVELS {
                    Format: format,
                    SampleCount: 4,
                    ..Default::default()
                };
                // SAFETY: Each query writes the one structure it is given, of the size given.
                let (flags, quality) = (
                    cx.device.CheckFeatureSupport(
                        D3D12_FEATURE_FORMAT_SUPPORT,
                        (&raw mut support).cast(),
                        size_of_val(&support) as u32,
                    ),
                    cx.device.CheckFeatureSupport(
                        D3D12_FEATURE_MULTISAMPLE_QUALITY_LEVELS,
                        (&raw mut four).cast(),
                        size_of_val(&four) as u32,
                    ),
                );
                let flags = flags.map_or(0, |()| support.Support1.0);
                let four = quality.is_ok() && four.NumQualityLevels > 0;
                cx.formats.insert(format.0, (flags, four));
            }
            Ok(cx)
        }
    }

    /// Whether `format` has every flag of `needs`.
    pub fn supports(&self, format: DXGI_FORMAT, needs: D3D12_FORMAT_SUPPORT1) -> bool {
        self.formats
            .get(&format.0)
            .is_some_and(|(flags, _)| flags & needs.0 == needs.0)
    }

    /// Whether `format` renders at four samples.
    pub fn four_samples(&self, format: DXGI_FORMAT) -> bool {
        self.formats.get(&format.0).is_some_and(|(_, four)| *four)
    }

    /// Takes the debug layer's stored messages, every severity.
    pub fn messages(&self) -> Vec<String> {
        let Some(info) = &self.info else {
            return vec![];
        };
        let mut out = Vec::new();
        // SAFETY: Each message is copied into a buffer of the length the queue reports, aligned
        // for `D3D12_MESSAGE`, before the next call; the description lies inside that buffer.
        unsafe {
            for i in 0..info.GetNumStoredMessages() {
                let mut len = 0;
                if info.GetMessage(i, None, &mut len).is_err() {
                    continue;
                }
                let mut buffer = vec![0u64; len.div_ceil(8)];
                let message = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if info.GetMessage(i, Some(message), &mut len).is_ok() {
                    let m = &*message;
                    let text = std::slice::from_raw_parts(
                        m.pDescription,
                        m.DescriptionByteLength.saturating_sub(1),
                    );
                    out.push(format!(
                        "{:?} {:?}: {}",
                        m.Severity,
                        m.ID,
                        String::from_utf8_lossy(text)
                    ));
                }
            }
            info.ClearStoredMessages();
        }
        out
    }

    pub fn buffer(&self, size: u64, memory: Memory) -> Result<Resource> {
        let (heap, state) = match memory {
            Memory::Device => (D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON),
            Memory::Upload => (D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ),
            Memory::Readback => (D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST),
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let resource = self.committed(heap, &desc, state, None)?;
        // SAFETY: A buffer resource of this device.
        let va = unsafe { resource.GetGPUVirtualAddress() };
        let mapped = if memory == Memory::Upload {
            let mut ptr = std::ptr::null_mut();
            // SAFETY: An upload heap buffer may stay mapped for its lifetime; the empty read
            // range says the CPU reads nothing.
            unsafe {
                resource.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }), Some(&mut ptr))?;
            }
            ptr.cast()
        } else {
            std::ptr::null_mut()
        };
        Ok(Resource {
            raw: resource,
            va,
            mapped,
            size,
        })
    }

    pub fn texture(
        &self,
        desc: &D3D12_RESOURCE_DESC,
        state: D3D12_RESOURCE_STATES,
    ) -> Result<Resource> {
        let raw = self.committed(D3D12_HEAP_TYPE_DEFAULT, desc, state, None)?;
        Ok(Resource {
            raw,
            va: 0,
            mapped: std::ptr::null_mut(),
            size: 0,
        })
    }

    /// A committed resource. Its heap is zeroed at creation (no `CREATE_NOT_ZEROED`).
    fn committed(
        &self,
        heap: D3D12_HEAP_TYPE,
        desc: &D3D12_RESOURCE_DESC,
        state: D3D12_RESOURCE_STATES,
        clear: Option<&D3D12_CLEAR_VALUE>,
    ) -> Result<ID3D12Resource> {
        let mut out: Option<ID3D12Resource> = None;
        // SAFETY: The descriptions are complete and outlive the call; the out pointer is valid.
        unsafe {
            self.device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: heap,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                desc,
                state,
                clear.map(|c| c as *const _),
                &mut out,
            )?;
        }
        out.ok_or_else(|| Error::from(DXGI_ERROR_DEVICE_REMOVED))
    }

    /// The placed footprint of one subresource as a buffer at offset zero: its layout, row
    /// count and total bytes.
    pub fn footprint(
        &self,
        desc: &D3D12_RESOURCE_DESC,
        subresource: u32,
    ) -> (D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u64) {
        let mut layout = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut total = 0;
        // SAFETY: The out pointers name one element each, matching the one subresource asked.
        unsafe {
            self.device.GetCopyableFootprints(
                desc,
                subresource,
                1,
                0,
                Some(&mut layout),
                None,
                None,
                Some(&mut total),
            );
        }
        (layout, total)
    }

    /// Copies `bytes` into a persistently mapped upload buffer at `offset`.
    pub fn upload(&self, buffer: &Resource, offset: u64, bytes: &[u8]) {
        let base = buffer.mapped;
        assert!(
            !base.is_null() && offset + bytes.len() as u64 <= buffer.size,
            "upload inside a mapped chunk"
        );
        // SAFETY: The chunk is mapped for its lifetime, the range lies inside it (asserted),
        // and no submission that reads this range is in flight: the belt hands out a range
        // only after the fence value of its last use.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), base.add(offset as usize), bytes.len());
        }
    }

    /// Reads `len` bytes of a readback buffer whose copy has completed.
    pub fn read(&self, buffer: &Resource, len: usize) -> Result<Vec<u8>> {
        let mut ptr = std::ptr::null_mut();
        // SAFETY: The buffer is in a readback heap and the fence value of the copy into it has
        // been reached; the mapped range is inside the buffer, which is unmapped before return.
        unsafe {
            buffer
                .raw
                .Map(0, Some(&D3D12_RANGE { Begin: 0, End: len }), Some(&mut ptr))?;
            let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len).to_vec();
            buffer.raw.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            Ok(bytes)
        }
    }

    pub fn render_target(&self, texture: &Resource, format: DXGI_FORMAT, samples: u32, slot: u32) {
        let desc = D3D12_RENDER_TARGET_VIEW_DESC {
            Format: format,
            ViewDimension: if samples > 1 {
                D3D12_RTV_DIMENSION_TEXTURE2DMS
            } else {
                D3D12_RTV_DIMENSION_TEXTURE2D
            },
            ..Default::default()
        };
        // SAFETY: The slot is inside the CPU-only RTV heap and assigned to this view alone.
        unsafe {
            self.device
                .CreateRenderTargetView(&texture.raw, Some(&desc), self.rtv.cpu(slot));
        }
    }

    pub fn depth_target(&self, texture: &Resource, samples: u32, slot: u32) {
        let desc = D3D12_DEPTH_STENCIL_VIEW_DESC {
            Format: DXGI_FORMAT_D32_FLOAT,
            ViewDimension: if samples > 1 {
                D3D12_DSV_DIMENSION_TEXTURE2DMS
            } else {
                D3D12_DSV_DIMENSION_TEXTURE2D
            },
            ..Default::default()
        };
        // SAFETY: The slot is inside the CPU-only DSV heap and assigned to this view alone.
        unsafe {
            self.device
                .CreateDepthStencilView(&texture.raw, Some(&desc), self.dsv.cpu(slot));
        }
    }

    /// A uniform buffer view at a slot of the shader-visible heap.
    pub fn constants(&self, buffer: &Resource, offset: u64, size: u32, slot: u32) {
        let desc = D3D12_CONSTANT_BUFFER_VIEW_DESC {
            BufferLocation: buffer.va + offset,
            SizeInBytes: size,
        };
        // SAFETY: The range lies inside the buffer (validated, sizes rounded inside its
        // 256-byte allocation), and the slot is assigned to this group until it retires.
        unsafe {
            self.device
                .CreateConstantBufferView(Some(&desc), self.views.cpu(slot));
        }
    }

    pub fn shader_resource(
        &self,
        resource: &Resource,
        desc: &D3D12_SHADER_RESOURCE_VIEW_DESC,
        slot: u32,
    ) {
        // SAFETY: The description matches the resource (built by the caller from its own
        // description), and the slot is assigned to this group until it retires.
        unsafe {
            self.device
                .CreateShaderResourceView(&resource.raw, Some(desc), self.views.cpu(slot));
        }
    }

    pub fn sampler(&self, desc: &D3D12_SAMPLER_DESC, slot: u32) {
        // SAFETY: The slot lies in the shader-visible sampler heap and is assigned to this
        // group until it retires.
        unsafe { self.device.CreateSampler(desc, self.samplers.cpu(slot)) }
    }

    pub fn root_signature(
        &self,
        parameters: &[D3D12_ROOT_PARAMETER],
    ) -> std::result::Result<ID3D12RootSignature, String> {
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: parameters.len() as u32,
            pParameters: parameters.as_ptr(),
            NumStaticSamplers: 0,
            pStaticSamplers: std::ptr::null(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        };
        let mut blob: Option<ID3DBlob> = None;
        let mut error: Option<ID3DBlob> = None;
        // SAFETY: The parameters and their ranges outlive serialization; the blob's bytes are
        // read while the blob is held.
        unsafe {
            let serialized = D3D12SerializeRootSignature(
                &desc,
                D3D_ROOT_SIGNATURE_VERSION_1_0,
                &mut blob,
                Some(&mut error),
            );
            if let Err(e) = serialized {
                let text = error.map(|b| blob_text(&b)).unwrap_or_default();
                return Err(failure(&format!("root signature: {text}"), &e));
            }
            let blob = blob.ok_or("Direct3D 12 root signature blob missing")?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            self.device
                .CreateRootSignature(0, bytes)
                .map_err(|e| failure("root signature", &e))
        }
    }

    /// A pipeline state from a description whose pointers (bytecode, input elements and their
    /// semantic names) the caller keeps alive through the call.
    /// A pipeline state. `untaken` says the fragment entry writes a location no target of
    /// this pipeline takes, which the interface allows and the runtime discards: only then is
    /// the layer's report of that write left unstored, for this call alone.
    pub fn pipeline(
        &self,
        root: &ID3D12RootSignature,
        mut desc: D3D12_GRAPHICS_PIPELINE_STATE_DESC,
        untaken: bool,
    ) -> Result<ID3D12PipelineState> {
        desc.pRootSignature = borrowed(root);
        let scoped = self.info.as_ref().filter(|_| untaken);
        if let Some(info) = scoped {
            let mut ids = [D3D12_MESSAGE_ID_CREATEGRAPHICSPIPELINESTATE_RENDERTARGETVIEW_NOT_SET];
            let filter = D3D12_INFO_QUEUE_FILTER {
                DenyList: D3D12_INFO_QUEUE_FILTER_DESC {
                    NumIDs: 1,
                    pIDList: ids.as_mut_ptr(),
                    ..Default::default()
                },
                ..Default::default()
            };
            // SAFETY: The filter and its list outlive the calls; the copy pushed here is
            // popped after the pipeline call.
            unsafe {
                info.PushCopyOfStorageFilter()?;
                info.AddStorageFilterEntries(&filter)?;
            }
        }
        // SAFETY: Every pointer in the description is live for the call (the caller's
        // contract), and the root signature is borrowed without changing its count.
        let state = unsafe { self.device.CreateGraphicsPipelineState(&desc) };
        if let Some(info) = scoped {
            // SAFETY: Pops the copy pushed above.
            unsafe { info.PopStorageFilter() };
        }
        state
    }

    pub fn encoder(&self) -> Result<Encoder> {
        // SAFETY: Creates a direct allocator and a closed list of the live device.
        unsafe {
            let allocator: ID3D12CommandAllocator = self
                .device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &allocator,
                None,
            )?;
            list.Close()?;
            Ok(Encoder { allocator, list })
        }
    }

    /// Executes the closed list, presents each swap chain once, and signals `value` after
    /// them. An error means the list did not reach the queue; otherwise what the present and
    /// signal calls returned is reported, presenting stopping after a present that reports a
    /// removal.
    pub fn submit(
        &self,
        encoder: &Encoder,
        value: u64,
        presents: &[&Swapchain],
    ) -> Result<Submitted> {
        // SAFETY: The list is closed, its allocator is not reset until `value` is reached,
        // and every object it names is held until then; each swap chain belongs to this
        // queue, and the list left its current back buffer in the present state.
        unsafe {
            #[cfg(test)]
            if self.failing(Call::Execute) {
                return Err(Error::from(windows::Win32::Foundation::E_FAIL));
            }
            let list = encoder.list.cast::<ID3D12CommandList>()?;
            self.queue.ExecuteCommandLists(&[Some(list)]);
            let present = |chain: &Swapchain| {
                #[cfg(test)]
                let injected = self.present_status.borrow_mut().pop_front();
                #[cfg(test)]
                self.presents.set(self.presents.get() + 1);
                #[cfg(test)]
                if let Some(error) = injected.filter(|s| s.is_err()) {
                    return error;
                }
                #[cfg(test)]
                if self.failing(Call::Present) {
                    return DXGI_ERROR_INVALID_CALL;
                }
                let status = match &chain.chain {
                    Chain::Dxgi { raw, .. } => raw.Present(1, DXGI_PRESENT(0)),
                    #[cfg(test)]
                    Chain::Double { current, free } => {
                        current.set((current.get() + 1) % SWAP_BUFFERS as usize);
                        free.set((free.get() + 1).min(SWAP_BUFFERS - 1));
                        windows::core::HRESULT(0)
                    }
                };
                #[cfg(test)]
                let status = injected.unwrap_or(status);
                status
            };
            let mut statuses = vec![];
            for chain in presents {
                let status = present(chain);
                statuses.push(status);
                if removed(&Error::from(status)) {
                    break;
                }
            }
            #[cfg(test)]
            if self.fail_signal.get() || self.failing(Call::Signal) {
                return Ok(Submitted {
                    statuses,
                    signal: Err(Error::from(windows::Win32::Foundation::E_FAIL)),
                });
            }
            let signal = self.queue.Signal(&self.fence, value);
            Ok(Submitted { statuses, signal })
        }
    }

    /// The last completed value, read without waiting. A removed device reports `u64::MAX`.
    pub fn completed(&self) -> u64 {
        // SAFETY: A read of the live fence.
        let value = unsafe { self.fence.GetCompletedValue() };
        #[cfg(test)]
        if let Some(held) = self.held.get().filter(|_| value != u64::MAX) {
            return value.min(held);
        }
        value
    }

    /// Waits up to `ms` for `value`; true only when the fence has reached it. A wake is not
    /// taken as completion: an earlier wait that timed out leaves its registration on the
    /// event, which an older value's completion can still signal.
    pub fn wait(&self, value: u64, ms: u32) -> Result<bool> {
        #[cfg(test)]
        if self.failing(Call::Wait) {
            return Err(Error::from(windows::Win32::Foundation::E_FAIL));
        }
        #[cfg(test)]
        if self.wait_times_out.get().is_some_and(|from| value >= from) {
            return Ok(false);
        }
        if self.completed() >= value {
            return Ok(true);
        }
        // SAFETY: The event belongs to this context; a stale signal on it is harmless because
        // the result is read from the fence below.
        unsafe {
            self.fence.SetEventOnCompletion(value, self.event)?;
            let _ = WaitForSingleObject(self.event, ms);
        }
        Ok(self.completed() >= value)
    }

    pub fn removed_reason(&self) -> Option<Error> {
        // SAFETY: A query of the live device.
        unsafe { self.device.GetDeviceRemovedReason() }.err()
    }

    /// Sets the fence from the CPU, as a test double for completion.
    #[cfg(test)]
    pub fn signal_from_cpu(&self, value: u64) {
        // SAFETY: A CPU-side signal of the live fence; it only raises the completed value.
        unsafe { self.fence.Signal(value) }.expect("CPU fence signal");
    }

    /// Signals `value` on the queue, ordered after every list executed there.
    pub fn signal_queue(&self, value: u64) -> Result<()> {
        #[cfg(test)]
        if self.fail_signal.get() || self.failing(Call::Requeue) {
            return Err(Error::from(windows::Win32::Foundation::E_FAIL));
        }
        // SAFETY: A queue signal of the live fence, ordered after the executed lists.
        unsafe { self.queue.Signal(&self.fence, value) }
    }

    /// Removes this process's device through the public debug entry point, as a driver
    /// removal would.
    #[cfg(test)]
    pub fn remove_device(&self) {
        let device: ID3D12Device5 = self.device.cast().expect("ID3D12Device5");
        // SAFETY: Removes the device this context owns; every later call reports removal.
        unsafe { device.RemoveDevice() }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: The event was created by this context and is not waited on after this.
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}

fn blob_text(blob: &ID3DBlob) -> String {
    // SAFETY: The blob holds the bytes it reports while it is held.
    unsafe {
        String::from_utf8_lossy(std::slice::from_raw_parts(
            blob.GetBufferPointer().cast::<u8>(),
            blob.GetBufferSize(),
        ))
        .into_owned()
    }
}

/// A command allocator and its list. The allocator is reset only after the fence value of its
/// last submission.
pub(crate) struct Encoder {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
}

#[cfg(test)]
thread_local! {
    /// A seed: each transition of a batch goes to the runtime in a call of its own.
    pub static SPLIT_BARRIERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What this thread's lists recorded, in order: each `ResourceBarrier` call, with the
    /// transitions passed to the runtime, and the marks the recorder makes at each command
    /// and transition point.
    pub static RECORDED: std::cell::RefCell<Vec<Recorded>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A transition as a `ResourceBarrier` call passed it: the resource's interface pointer, the
/// subresource (`None` for all) and the states.
#[cfg(test)]
pub type Observed = (
    usize,
    Option<u32>,
    D3D12_RESOURCE_STATES,
    D3D12_RESOURCE_STATES,
);

#[cfg(test)]
pub enum Recorded {
    Mark(String),
    Barriers(Vec<Observed>),
    /// Native work: a copy, clear, draw, resolve or render target binding.
    Work,
}

/// A transition as the call passed it, read back from the runtime's structure.
#[cfg(test)]
fn observe(barrier: &D3D12_RESOURCE_BARRIER) -> Observed {
    assert_eq!(barrier.Type, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION);
    // SAFETY: The barrier's type is a transition (asserted), so its union holds one.
    let t = unsafe { &barrier.Anonymous.Transition };
    let resource = t.pResource.as_ref().map_or(0, |r| r.as_raw() as usize);
    let sub = (t.Subresource != D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES).then_some(t.Subresource);
    (resource, sub, t.StateBefore, t.StateAfter)
}

/// One state transition of a subresource, or of every subresource when `subresource` is
/// `None`.
pub(crate) struct Transition<'a> {
    pub resource: &'a ID3D12Resource,
    pub subresource: Option<u32>,
    pub before: D3D12_RESOURCE_STATES,
    pub after: D3D12_RESOURCE_STATES,
}

/// One end of a texture copy: a subresource, or a footprint in a buffer.
pub(crate) enum Place<'a> {
    Subresource(&'a ID3D12Resource, u32),
    Footprint(&'a ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT),
}

impl Place<'_> {
    fn location(&self) -> D3D12_TEXTURE_COPY_LOCATION {
        match *self {
            Place::Subresource(resource, index) => D3D12_TEXTURE_COPY_LOCATION {
                pResource: borrowed(resource),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: index,
                },
            },
            Place::Footprint(resource, footprint) => D3D12_TEXTURE_COPY_LOCATION {
                pResource: borrowed(resource),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: footprint,
                },
            },
        }
    }
}

// Every method records into an open list. SAFETY for each block below: the list is open
// (between `begin` and `close`), the objects it names are held by the executor until the
// fence value of this submission, descriptor handles name slots of this context's heaps, and
// shared validation and preflight established the ranges, states and formats each call needs.
impl Encoder {
    pub fn begin(&self, cx: &Context) -> Result<()> {
        #[cfg(test)]
        if cx.failing(Call::Begin) {
            return Err(Error::from(windows::Win32::Foundation::E_FAIL));
        }
        // SAFETY: The allocator's last submission has completed (the pool returns it only
        // after its fence value), so it and its list may be reset.
        unsafe {
            self.allocator.Reset()?;
            self.list.Reset(&self.allocator, None)?;
            self.list
                .SetDescriptorHeaps(&[Some(cx.views.raw.clone()), Some(cx.samplers.raw.clone())]);
        }
        Ok(())
    }

    pub fn close(&self, cx: &Context) -> Result<()> {
        let _ = cx;
        #[cfg(test)]
        if cx.failing(Call::Close) {
            return Err(Error::from(windows::Win32::Foundation::E_FAIL));
        }
        // SAFETY: See the block comment above.
        unsafe { self.list.Close() }
    }

    pub fn barriers(&self, transitions: &[Transition<'_>]) {
        if transitions.is_empty() {
            return;
        }
        let barriers: Vec<_> = transitions
            .iter()
            .map(|t| D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        pResource: borrowed(t.resource),
                        Subresource: t
                            .subresource
                            .unwrap_or(D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES),
                        StateBefore: t.before,
                        StateAfter: t.after,
                    }),
                },
            })
            .collect();
        #[cfg(test)]
        if SPLIT_BARRIERS.with(std::cell::Cell::get) {
            for b in &barriers {
                self.resource_barrier(std::slice::from_ref(b));
            }
            return;
        }
        self.resource_barrier(&barriers);
    }

    /// Makes one `ResourceBarrier` call with exactly `barriers`, as test builds record it.
    fn resource_barrier(&self, barriers: &[D3D12_RESOURCE_BARRIER]) {
        #[cfg(test)]
        RECORDED.with(|r| {
            r.borrow_mut()
                .push(Recorded::Barriers(barriers.iter().map(observe).collect()))
        });
        // SAFETY: See the block comment above; the barriers borrow live resources.
        unsafe { self.list.ResourceBarrier(barriers) }
    }

    /// Marks a command or transition point in the record test builds keep.
    #[cfg(test)]
    pub fn mark(&self, label: String) {
        RECORDED.with(|r| r.borrow_mut().push(Recorded::Mark(label)));
    }

    /// Records native work in the record test builds keep.
    fn work(&self) {
        #[cfg(test)]
        RECORDED.with(|r| r.borrow_mut().push(Recorded::Work));
    }

    pub fn copy_buffer(
        &self,
        dst: &Resource,
        dst_offset: u64,
        src: &Resource,
        src_offset: u64,
        len: u64,
    ) {
        self.work();
        // SAFETY: See the block comment above.
        unsafe {
            self.list
                .CopyBufferRegion(&dst.raw, dst_offset, &src.raw, src_offset, len)
        }
    }

    pub fn copy_texture(
        &self,
        dst: Place<'_>,
        x: u32,
        y: u32,
        src: Place<'_>,
        region: Option<D3D12_BOX>,
    ) {
        self.work();
        let (dst, src) = (dst.location(), src.location());
        // SAFETY: See the block comment above; the locations borrow live resources.
        unsafe {
            self.list
                .CopyTextureRegion(&dst, x, y, 0, &src, region.as_ref().map(|b| b as *const _))
        }
    }

    pub fn targets(
        &self,
        colors: &[D3D12_CPU_DESCRIPTOR_HANDLE],
        depth: Option<D3D12_CPU_DESCRIPTOR_HANDLE>,
    ) {
        self.work();
        // SAFETY: See the block comment above.
        unsafe {
            self.list.OMSetRenderTargets(
                colors.len() as u32,
                (!colors.is_empty()).then_some(colors.as_ptr()),
                false,
                depth.as_ref().map(|d| d as *const _),
            )
        }
    }

    pub fn clear_color(&self, view: D3D12_CPU_DESCRIPTOR_HANDLE, color: [f32; 4]) {
        self.work();
        // SAFETY: See the block comment above.
        unsafe { self.list.ClearRenderTargetView(view, &color, None) }
    }

    pub fn clear_depth(&self, view: D3D12_CPU_DESCRIPTOR_HANDLE, depth: f32) {
        self.work();
        // SAFETY: See the block comment above.
        unsafe {
            self.list
                .ClearDepthStencilView(view, D3D12_CLEAR_FLAG_DEPTH, depth, 0, None)
        }
    }

    pub fn viewport(&self, viewport: D3D12_VIEWPORT) {
        // SAFETY: See the block comment above.
        unsafe { self.list.RSSetViewports(&[viewport]) }
    }

    pub fn scissor(&self, rect: RECT) {
        // SAFETY: See the block comment above.
        unsafe { self.list.RSSetScissorRects(&[rect]) }
    }

    pub fn blend_constant(&self, color: [f32; 4]) {
        // SAFETY: See the block comment above.
        unsafe { self.list.OMSetBlendFactor(Some(&color)) }
    }

    pub fn pipeline(
        &self,
        pipeline: &ID3D12PipelineState,
        root: &ID3D12RootSignature,
        topology: D3D_PRIMITIVE_TOPOLOGY,
    ) {
        // SAFETY: See the block comment above.
        unsafe {
            self.list.SetPipelineState(pipeline);
            self.list.SetGraphicsRootSignature(root);
            self.list.IASetPrimitiveTopology(topology);
        }
    }

    pub fn table(&self, parameter: u32, base: D3D12_GPU_DESCRIPTOR_HANDLE) {
        // SAFETY: See the block comment above; the parameter is a table of the bound root
        // signature and the base is the group's first slot of the matching heap.
        unsafe { self.list.SetGraphicsRootDescriptorTable(parameter, base) }
    }

    /// The first vertex and first instance the shader adds to its vertex and instance index.
    pub fn special_constants(&self, values: [u32; 3]) {
        // SAFETY: Parameter zero of every root signature is three constants; the source is
        // three values.
        unsafe {
            self.list
                .SetGraphicsRoot32BitConstants(0, 3, values.as_ptr().cast(), 0)
        }
    }

    pub fn vertex_buffers(&self, slot: u32, views: &[D3D12_VERTEX_BUFFER_VIEW]) {
        // SAFETY: See the block comment above.
        unsafe { self.list.IASetVertexBuffers(slot, Some(views)) }
    }

    pub fn index_buffer(&self, view: D3D12_INDEX_BUFFER_VIEW) {
        // SAFETY: See the block comment above.
        unsafe { self.list.IASetIndexBuffer(Some(&view)) }
    }

    pub fn draw(&self, vertices: u32, instances: u32, first_vertex: u32, first_instance: u32) {
        self.work();
        // SAFETY: See the block comment above; preflight bounded the spans.
        unsafe {
            self.list
                .DrawInstanced(vertices, instances, first_vertex, first_instance)
        }
    }

    pub fn draw_indexed(
        &self,
        indices: u32,
        instances: u32,
        first_index: u32,
        base_vertex: i32,
        first_instance: u32,
    ) {
        self.work();
        // SAFETY: See the block comment above; the input assembler reads zero outside the
        // bound index and vertex buffer views.
        unsafe {
            self.list.DrawIndexedInstanced(
                indices,
                instances,
                first_index,
                base_vertex,
                first_instance,
            )
        }
    }

    pub fn resolve(&self, dst: &Resource, src: &Resource, format: DXGI_FORMAT) {
        self.work();
        // SAFETY: See the block comment above; both are one-level textures of `format`.
        unsafe {
            self.list
                .ResolveSubresource(&dst.raw, 0, &src.raw, 0, format)
        }
    }
}
