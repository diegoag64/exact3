use exact_gpu_device::*;
use exact_gpu_wgpu::WgpuDevice;
use wasm_bindgen::prelude::*;

/// One browser device. Creation and malformed frame bytes return a textual refusal.
#[wasm_bindgen]
pub struct WebDevice {
    device: WgpuDevice,
    #[cfg(debug_assertions)]
    accept_stale: bool,
}
#[wasm_bindgen]
impl WebDevice {
    /// Creates one stable session; absent WebGPU is refused with a repair instruction.
    pub async fn make(canvas: JsValue) -> Result<WebDevice, JsValue> {
        let navigator = js_sys::Reflect::get(&js_sys::global(), &"navigator".into())?;
        let gpu = js_sys::Reflect::get(&navigator, &"gpu".into())?;
        if gpu.is_null() || gpu.is_undefined() {
            return Err(JsValue::from_str(
                "WebGPU unavailable; fix: enable WebGPU in a supported secure browser",
            ));
        }
        let device = WgpuDevice::new(Capabilities::default())
            .await
            .map_err(|e| JsValue::from_str(&e))?;
        let mut session = Self {
            device,
            #[cfg(debug_assertions)]
            accept_stale: false,
        };
        if !canvas.is_undefined() {
            session.attach(0, canvas).await?;
        }
        Ok(session)
    }
    /// Recovers only a lost device. A refusal preserves this session for retry.
    pub async fn recover(&mut self) -> Result<(), JsValue> {
        self.device
            .recover_device()
            .await
            .map_err(|e| JsValue::from_str(&e))
    }
    /// A host calls attachment methods from Lifecycle actions; detached presents are refused.
    pub async fn attach(&mut self, surface: u32, canvas: JsValue) -> Result<(), JsValue> {
        let (target, width, height) =
            if let Some(c) = canvas.dyn_ref::<web_sys::HtmlCanvasElement>() {
                (
                    wgpu::SurfaceTarget::Canvas(c.clone()),
                    c.width(),
                    c.height(),
                )
            } else if let Some(c) = canvas.dyn_ref::<web_sys::OffscreenCanvas>() {
                (
                    wgpu::SurfaceTarget::OffscreenCanvas(c.clone()),
                    c.width(),
                    c.height(),
                )
            } else {
                return Err(JsValue::from_str(
                    "canvas refused; fix: provide HTMLCanvasElement or OffscreenCanvas",
                ));
            };
        self.device
            .attach(SurfaceId(surface), target, Size { width, height })
            .await
            .map_err(|e| JsValue::from_str(&e))
    }
    /// Reconfigures an attached canvas; invalid sizes keep the previous configuration.
    pub async fn resize(&mut self, surface: u32, width: u32, height: u32) -> Result<(), JsValue> {
        self.device
            .resize(SurfaceId(surface), Size { width, height })
            .await
            .map_err(|e| JsValue::from_str(&e))
    }
    /// Removes an attachment; a detached id cannot be presented until attached again.
    pub fn detach(&mut self, surface: u32) -> Result<(), JsValue> {
        self.device
            .detach(SurfaceId(surface))
            .map_err(|e| JsValue::from_str(&e))
    }
    /// Reports the creating adapter, including its software fallback flag.
    pub fn adapter(&self) -> Result<JsValue, JsValue> {
        let info =
            js_sys::Reflect::get(self.device.browser_device().as_ref(), &"adapterInfo".into())?;
        let out = js_sys::Object::new();
        for key in [
            "vendor",
            "architecture",
            "device",
            "description",
            "isFallbackAdapter",
        ] {
            js_sys::Reflect::set(
                &out,
                &key.into(),
                &js_sys::Reflect::get(&info, &key.into())?,
            )?;
        }
        Ok(out.into())
    }
    /// The browser loss promise wakes an idle host without a polling callback.
    pub fn lost(&self) -> js_sys::Promise {
        self.device.browser_device().lost().unchecked_into()
    }
    /// Current handle generation; only successful recovery advances it.
    pub fn generation(&self) -> u32 {
        self.device.generation()
    }
    /// Whether submissions, scopes or readbacks still require a host poll.
    pub fn pending(&self) -> bool {
        self.device.pending()
    }
    /// Decodes one frame; malformed bytes are refused without submitting any commands.
    pub fn submit(&mut self, id: u64, bytes: &[u8]) -> Result<(), JsValue> {
        let frame = decode(bytes).map_err(|e| {
            JsValue::from_str(&format!(
                "frame refused: {}; fix: send a complete encoded frame",
                e.0
            ))
        })?;
        #[cfg(debug_assertions)]
        let frame = if self.accept_stale {
            let mut frame = frame;
            for c in &mut frame.commands {
                if let Command::WriteBuffer { buffer, .. } = c {
                    buffer.generation = self.device.generation();
                }
            }
            frame
        } else {
            frame
        };
        self.device.submit(SubmissionId(id), &frame);
        Ok(())
    }
    /// Drives staged frames and returns a versioned reply batch; never waits for completion.
    pub fn poll(&mut self) -> Vec<u8> {
        encode_replies(&self.device.poll())
    }
}
#[cfg(debug_assertions)]
#[wasm_bindgen]
impl WebDevice {
    pub fn destroy(&self) {
        self.device.browser_device().destroy();
    }
    #[wasm_bindgen(js_name = failRecoveryOnce)]
    pub fn fail_recovery_once(&mut self) {
        self.device.fail_recovery_once();
    }
    #[wasm_bindgen(js_name = seedQueueOrder)]
    pub fn seed_queue_order(&mut self) {
        self.device.seed_queue_order();
    }
    #[wasm_bindgen(js_name = seedExcessUpload)]
    pub fn seed_excess_upload(&mut self, enabled: bool) {
        self.device.seed_excess_upload(enabled);
    }
    #[wasm_bindgen(js_name = seedLossGuard)]
    pub fn seed_loss_guard(&self) {
        self.device.seed_browser_loss_guard();
    }
    #[wasm_bindgen(js_name = seedStaleHandle)]
    pub fn seed_stale_handle(&mut self) {
        self.accept_stale = true;
    }
    /// Acceptance-only measurement at the implementation's upload call.
    pub fn uploaded(&self) -> u64 {
        self.device.uploaded_bytes()
    }
}
#[cfg(debug_assertions)]
#[wasm_bindgen]
pub fn fixture(generation: u32, kind: u32, k: u32) -> Vec<u8> {
    encode(&exact_gpu_web_fixture::case(generation, kind, k))
}

#[cfg(debug_assertions)]
#[wasm_bindgen(js_name = fixtureSurface)]
pub fn fixture_surface(generation: u32, surface: u32, side: u32, slot: u32) -> Vec<u8> {
    encode(&exact_gpu_web_fixture::scene_at(
        generation,
        SurfaceId(surface),
        Size {
            width: side,
            height: side,
        },
        slot,
    ))
}
