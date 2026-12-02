use super::*;
use exact_kernel::{arena::NodeArena, KernelError, PropId};

impl<S: Answering> Interim<S> {
    pub(super) fn boot_with_insets(&self, mut kernel: Kernel) -> Kernel {
        if self.initial_insets != SafeAreaInsets::default() {
            set_insets(&mut kernel, self.initial_insets)
                .expect("the host viewport sample was validated");
        }
        kernel
    }

    /// Read the kernel's existing layout stamp for a development witness.
    pub fn viewport_layout_pass(&self) -> u64 {
        self.runner
            .as_ref()
            .map_or(0, |runner| runner.kernel().layout_stamp().2)
    }

    /// The first viewport-fit row in tree order, available before the first scene.
    pub fn viewport_cover(&self) -> bool {
        let Some(runner) = &self.runner else {
            return false;
        };
        let kernel = runner.kernel();
        if !kernel.has_prop(PropId::ViewportFit) {
            return false;
        }
        let arena = kernel.arena();
        arena
            .roots()
            .iter()
            .find_map(|&root| viewport_fit(arena, root))
            == Some("cover")
    }

    pub(super) fn held_insets(&self) -> SafeAreaInsets {
        self.runner.as_ref().map_or(self.initial_insets, |runner| {
            let env = runner.kernel().arena().env();
            SafeAreaInsets {
                top: env.top,
                right: env.right,
                bottom: env.bottom,
                left: env.left,
            }
        })
    }

    pub(super) fn stage_viewport(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
        let resize = viewport != self.viewport;
        let inset_change = insets != self.held_insets();
        let Some(runner) = self.runner.as_mut() else {
            self.viewport = viewport;
            self.initial_insets = insets;
            return Verdict::Accepted;
        };
        let dirty = match inset_change
            .then(|| set_insets(runner.kernel_mut(), insets))
            .transpose()
        {
            Ok(dirty) => dirty.unwrap_or(false),
            Err(_) => return Verdict::AppRefused,
        };
        // The runner reanswers viewport resources once with the new size and insets.
        let Ok(receipt) =
            runner.set_viewport(f64::from(viewport.width), f64::from(viewport.height))
        else {
            return Verdict::AppRefused;
        };
        self.viewport = viewport;
        self.finish_host_commit(receipt.is_some());
        if resize || dirty || receipt.is_some() {
            Verdict::Accepted
        } else {
            Verdict::Idle
        }
    }
}

fn viewport_fit(arena: &NodeArena, slot: u32) -> Option<&str> {
    arena.props(slot).str(PropId::ViewportFit).or_else(|| {
        arena
            .children(slot)
            .iter()
            .find_map(|&child| viewport_fit(arena, child))
    })
}

fn set_insets(kernel: &mut Kernel, insets: SafeAreaInsets) -> Result<bool, KernelError> {
    let SafeAreaInsets {
        top,
        right,
        bottom,
        left,
    } = insets;
    let env = kernel.arena().env().with_insets(top, right, bottom, left);
    kernel.set_env(env)
}

pub(super) fn valid_insets(
    SafeAreaInsets {
        top,
        right,
        bottom,
        left,
    }: SafeAreaInsets,
) -> bool {
    [top, right, bottom, left]
        .into_iter()
        .all(|value| value.is_finite() && value >= 0.0)
}

macro_rules! inset_viewport {
    ($($implementation:tt)*) => {
        $($implementation)* {
            fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
                if !host::valid(viewport) || !valid_insets(insets) {
                    return Verdict::AppRefused;
                }
                let engine = self.interim();
                if engine.viewport == viewport && engine.held_insets() == insets {
                    return Verdict::Idle;
                }
                if let Err(verdict) = engine.drain_posted(Interim::input_event) {
                    return verdict;
                }
                self.interim().stage_viewport(viewport, insets)
            }
        }
    };
}
inset_viewport!(impl InsetViewport for Interim);
inset_viewport!(impl<S: Answering> InsetViewport for Calling<S>);
inset_viewport!(impl<const CLOCK: bool, const SHOWN: bool> InsetViewport for Interim<CapturedInputs<CLOCK, SHOWN>> where CapturedInputs<CLOCK, SHOWN>: Answering);
pub(super) use inset_viewport;
