//! The window's Metal screen as the windowed checks watch it: every frame given
//! to it is counted, the host's own first frames included, and a seed's double
//! changes one step of it here, in the check, never in the host.
use exact_game_native::metal::{MetalScreen, WindowLayer};
use exact_game_native::Screen;
use exact_gpu_device::{Capabilities, Command, Device, Frame, ReadbackId, Reply, SubmissionId};
use exact_gpu_wgpu::Presented;

/// A mutation a seed makes of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Double {
    /// Each present is submitted again, on a drawable of its own.
    #[cfg(debug_assertions)]
    PresentsTwice,
    /// A renewal keeps the layer it replaces in the view.
    #[cfg(debug_assertions)]
    RenewKeepsLayer,
    /// The first three presents after a resize find no drawable, so the
    /// repaint the resize owes waits.
    ResizeOwesRepaint,
}

pub struct Watched {
    pub metal: MetalScreen,
    pub double: Option<Double>,
    /// Shader modules made from source and by key, over every frame submitted.
    pub sources: usize,
    pub keyed: usize,
    #[cfg(debug_assertions)]
    kept: Vec<WindowLayer>,
    /// Submissions after a resize whose present the double reports as skipped.
    owed: Vec<SubmissionId>,
    owing: u32,
}

impl Watched {
    pub fn new(metal: MetalScreen, double: Option<Double>) -> Watched {
        Watched {
            metal,
            double,
            sources: 0,
            keyed: 0,
            #[cfg(debug_assertions)]
            kept: vec![],
            owed: vec![],
            owing: 0,
        }
    }
}

impl Device for Watched {
    fn capabilities(&self) -> Capabilities {
        self.metal.capabilities()
    }
    fn generation(&self) -> u32 {
        self.metal.generation()
    }
    fn compiles_source(&self) -> bool {
        self.metal.compiles_source()
    }
    fn submit(&mut self, id: SubmissionId, frame: &Frame) {
        for c in &frame.commands {
            self.sources += usize::from(matches!(c, Command::CreateShaderModule(..)));
            self.keyed += usize::from(matches!(c, Command::CreateBakedShaderModule(..)));
        }
        let present = frame
            .commands
            .iter()
            .find(|c| matches!(c, Command::Present { .. }));
        if present.is_some() && self.owing > 0 {
            self.owing -= 1;
            self.owed.push(id);
        }
        self.metal.submit(id, frame);
        #[cfg(debug_assertions)]
        if let (Some(present), Some(Double::PresentsTwice)) = (present, self.double) {
            let again = Frame {
                commands: vec![present.clone()],
                bytes: vec![],
            };
            self.metal.submit(SubmissionId(u64::MAX - id.0), &again);
        }
    }
    fn poll(&mut self) -> Vec<Reply> {
        self.metal.poll()
    }
}

impl Screen for Watched {
    type Surface = WindowLayer;
    fn presented(&self) -> Option<(SubmissionId, Presented)> {
        let presented = self.metal.presented();
        match presented {
            Some((id, Presented::Shown)) if self.owed.contains(&id) => Some((id, Presented::Again)),
            other => other,
        }
    }
    fn acquire(&mut self) -> Result<Presented, String> {
        self.metal.acquire()
    }
    fn release(&mut self) -> Result<(), String> {
        self.metal.release()
    }
    fn paces(&self) -> bool {
        self.metal.paces()
    }
    fn read_window(&mut self, into: ReadbackId) -> Result<(), String> {
        self.metal.read_window(into)
    }
    fn renew(
        &mut self,
        surface: WindowLayer,
    ) -> Result<Option<WindowLayer>, (String, WindowLayer)> {
        let old = self.metal.renew(surface)?;
        #[cfg(debug_assertions)]
        if self.double == Some(Double::RenewKeepsLayer) {
            self.kept.extend(old);
            return Ok(None);
        }
        Ok(old)
    }
    fn take_window(&mut self) -> Option<WindowLayer> {
        self.metal.take_window()
    }
    fn restore(&mut self, physical: bool) -> Result<(), String> {
        self.metal.restore(physical)
    }
    fn set_visible(&mut self, visible: bool) -> Result<(), String> {
        self.metal.set_visible(visible)
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String> {
        if self.double == Some(Double::ResizeOwesRepaint) {
            self.owing = 3;
        }
        self.metal.resize(pixels)
    }
    fn describe(&self) -> String {
        self.metal.describe()
    }
    fn register_shaders(&mut self, manifest: &[u8]) -> Result<(), String> {
        self.metal.register_shaders(manifest)
    }
}
