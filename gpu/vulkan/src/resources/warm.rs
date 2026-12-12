//! What a device keeps for its launch (LLP 1187 §9): its compile threads, and the small
//! pipeline of the executor's own that warms a thread.
//!
//! A thread's first native pipeline call costs several of its later ones on some drivers. So
//! every thread that makes a product's pipelines has first made and destroyed this one: the
//! thread that owns the device as the device opens, and a kept thread as it starts. The
//! pipeline is no product's: two modules of its own, a layout with no set and one colour
//! target, made with no pipeline cache.
use super::*;
use crate::{kept, presentation_mode::Warmth};

/// Registered vertex entries from which a device expects a run of pipelines and keeps
/// compile threads, made ahead of any frame: two batches' worth. A warmed thread makes a
/// small pipeline in about 3 ms where a kept thread's warming call takes about 40 (Adreno
/// 722), so a thread made as a frame arrives is of use only past a dozen pipelines; a thread
/// made ahead is warm by then. Below this count the asking thread makes every batch alone.
pub(crate) const RUN: usize = 16;

pub(crate) struct Launch<W: Warmth> {
    /// Ended before the kit its threads warm from is destroyed: the fields drop in order.
    pub kept: kept::Kept<W>,
    pub kit: Option<Kit>,
    /// Vertex entries registered with the device, counted to [`RUN`] and no further.
    entries: usize,
    /// A probe's setting places the native pipeline calls itself, so the device makes no
    /// compile thread of its own.
    #[cfg(test)]
    placed: bool,
}

impl<W: Warmth> Launch<W> {
    /// Opens with the calling thread warmed, or fails where warming it lost the device. A
    /// device a probe's setting opened cold warms nothing and has nothing to warm from until
    /// the probe asks.
    pub fn open(cx: &Rc<ffi::Context>) -> ffi::Result<Self> {
        let mut launch = Self {
            kept: kept::Kept::default(),
            kit: None,
            entries: 0,
            #[cfg(test)]
            placed: crate::model::cold(),
        };
        #[cfg(test)]
        if launch.placed {
            return Ok(launch);
        }
        launch.warm(cx)?;
        Ok(launch)
    }

    /// Makes the warming kit and warms the calling thread, which owns the device. A device
    /// lost in either is the failure. Anything else that refuses the kit or the pipeline
    /// leaves the device whole and usable, with that thread cold; with no kit, every kept
    /// thread starts cold too.
    pub fn warm(&mut self, cx: &Rc<ffi::Context>) -> ffi::Result<()> {
        match Kit::new(cx) {
            Ok(kit) => {
                kit.job().warm(&cx.compiler());
                self.kit = Some(kit);
            }
            Err(lost @ vk::Result::ERROR_DEVICE_LOST) => return Err(lost),
            Err(_) => {}
        }
        match cx.warming_lost() {
            true => Err(vk::Result::ERROR_DEVICE_LOST),
            false => Ok(()),
        }
    }

    /// Ends the kept threads before releasing anything they can touch.
    pub fn end(&mut self, until: std::time::Instant) -> ffi::Result<()> {
        match self.kept.end_by(Some(until)) {
            Ok(true) => Ok(()),
            Ok(false) => Err(vk::Result::TIMEOUT),
            Err(_) => Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY),
        }
    }

    /// What a thread that did not end in time can still touch, for its generation to keep
    /// with everything else it gives up: the threads, and what a thread warms from.
    pub fn abandon(&mut self) -> (kept::Kept<W>, Option<Kit>) {
        (std::mem::take(&mut self.kept), self.kit.take())
    }

    /// Counts the vertex entries of shaders newly registered, until the device holds a run
    /// of them, and makes its threads as it comes to: ahead of any frame.
    pub fn registered(
        &mut self,
        cx: &Rc<ffi::Context>,
        entries: impl IntoIterator<Item = usize>,
        loaded: bool,
    ) {
        if self.entries >= RUN {
            return;
        }
        for more in entries {
            self.entries += more;
            if self.entries >= RUN {
                self.keep(cx, loaded);
                self.kept.whole();
                return;
            }
        }
    }

    /// Makes every kept thread, where the device's registered shaders hold a run of vertex
    /// entries and no saved cache loaded: a loaded cache serves a launch's pipelines in less
    /// time than one thread's warming. A device below a run makes none.
    pub fn keep(&mut self, cx: &Rc<ffi::Context>, loaded: bool) {
        if self.entries < RUN || loaded {
            return;
        }
        #[cfg(test)]
        if self.placed {
            return;
        }
        let compiler = cx.compiler();
        let warm = || self.kit.as_ref().map(|kit| kit.task(&compiler));
        self.kept.grow(kept::MOST, warm, || cx.spawn_fault());
    }
}

/// A module of the warming pipeline: an entry `main` that writes zeros to its one output,
/// the position of a vertex or the first colour of a fragment.
fn warming_words(fragment: bool) -> Vec<u32> {
    let (model, decoration, value) = if fragment { (4, 30, 0) } else { (0, 11, 0) };
    let main = [0x6e69_616d, 0];
    let mut words = vec![0x0723_0203, 0x0001_0000, 0, 11, 0];
    // Capability Shader; memory model Logical GLSL450; the entry point and its interface.
    words.extend([0x0002_0011, 1, 0x0003_000e, 0, 1]);
    words.extend([0x0006_000f, model, 9, main[0], main[1], 6]);
    if fragment {
        // Execution mode OriginUpperLeft.
        words.extend([0x0003_0010, 9, 7]);
    }
    // Decorate the output: BuiltIn Position, or Location 0.
    words.extend([0x0004_0047, 6, decoration, value]);
    // void, its function type, float, vec4, an output pointer to it and the output.
    words.extend([0x0002_0013, 1, 0x0003_0021, 2, 1, 0x0003_0016, 3, 32]);
    words.extend([
        0x0004_0017,
        4,
        3,
        4,
        0x0004_0020,
        5,
        3,
        4,
        0x0004_003b,
        5,
        6,
        3,
    ]);
    // Zero, a vec4 of it, and a function that stores it.
    words.extend([0x0004_002b, 3, 7, 0, 0x0007_002c, 4, 8, 7, 7, 7, 7]);
    words.extend([0x0005_0036, 1, 9, 0, 2, 0x0002_00f8, 10]);
    words.extend([0x0003_003e, 6, 8, 0x0001_00fd, 0x0001_0038]);
    words
}

/// What the warming pipeline is made from, none of it a product's.
pub(crate) struct Kit {
    modules: [ffi::Owned<vk::ShaderModule>; 2],
    layout: ffi::Owned<vk::PipelineLayout>,
    pass: Option<ffi::Owned<vk::RenderPass>>,
    desc: PipelineDesc,
    view_mask: u32,
}

impl Kit {
    pub fn new(cx: &Rc<ffi::Context>) -> ffi::Result<Self> {
        let module = |fragment| {
            let words = warming_words(fragment);
            cx.shader(&vk::ShaderModuleCreateInfo::default().code(&words))
        };
        let desc = PipelineDesc {
            layout: Handle::new(0, 1),
            shader: Handle::new(0, 1),
            vertex_entry: ByteRange {
                offset: 0,
                length: 0,
            },
            fragment_entry: None,
            vertices: vec![],
            targets: vec![ColorTarget {
                format: Format::Rgba8Unorm,
                blend: None,
                write_mask: 15,
            }],
            depth: None,
            topology: Topology::TriangleList,
            strip_index: None,
            samples: SampleCount::One,
            cull: Cull::None,
            front: FrontFace::Ccw,
        };
        let pass = match cx.profile.rendering {
            Path::Legacy => Some(legacy::PassKey::pipeline(&desc).alone(cx)?),
            _ => None,
        };
        Ok(Self {
            modules: [module(false)?, module(true)?],
            layout: cx.pipeline_layout(&vk::PipelineLayoutCreateInfo::default())?,
            pass,
            view_mask: cx.view_mask,
            desc,
        })
    }

    /// The warming pipeline's record, which any thread makes it from.
    pub(super) fn job(&self) -> Prepared {
        let stage = |stage, module: &ffi::Owned<vk::ShaderModule>| {
            (stage, module.raw, CString::new("main").unwrap())
        };
        Prepared {
            desc: self.desc.clone(),
            stages: vec![
                stage(vk::ShaderStageFlags::VERTEX, &self.modules[0]),
                stage(vk::ShaderStageFlags::FRAGMENT, &self.modules[1]),
            ],
            layout: self.layout.raw,
            pass: self.pass.as_ref().map(|pass| pass.raw),
            view_mask: self.view_mask,
            feedback: false,
            #[cfg(test)]
            matched: Default::default(),
            #[cfg(all(test, feature = "corpus"))]
            fresh: vec![],
        }
    }

    /// A kept thread's first task: the warming pipeline, made and destroyed there.
    pub fn task(&self, compiler: &Arc<ffi::Compiler>) -> kept::Task {
        let (job, compiler) = (self.job(), compiler.clone());
        Box::new(move || job.warm(&compiler))
    }
}

impl Prepared {
    /// Makes this warming pipeline on the calling thread and destroys it. A driver that
    /// refuses it leaves the thread as it was, and the compiler records a device it lost.
    pub(super) fn warm(&self, compiler: &Arc<ffi::Compiler>) {
        let (made, _) = self.with_record(|info, _| compiler.warm(info));
        drop(made);
    }
}
