use super::*;
use exact_kernel::Offer;
impl<S: Answering> Interim<S> {
    pub(super) fn layout(&mut self) -> Result<(), String> {
        let result = self.layout_input();
        self.effects();
        result
    }
    pub(super) fn layout_input(&mut self) -> Result<(), String> {
        let Some(runner) = self.runner.as_mut() else {
            return Ok(());
        };
        let viewport = runner.set_viewport(self.viewport.width as f64, self.viewport.height as f64);
        let viewport_committed = matches!(&viewport, Ok(Some(_)));
        let result = viewport.and_then(|_| runner.set_root_font_size(self.viewport.font as f64));
        self.retire_after_commit(viewport_committed || matches!(&result, Ok(Some(_))));
        result.map_err(|e| format!("{e:?}"))?;
        let runner = self.runner.as_mut().expect("layout has a runner");
        #[cfg(exact_native)]
        let runner = {
            let _ = measure::layout!(self, 4, runner);
            self.native_blocks()?;
            self.runner.as_mut().expect("native layout has a runner")
        };
        for root in measure::layout!(self, 0, runner.roots()) {
            let v = self.viewport;
            let offer = Offer::definite(v.width, v.height);
            if measure::layout!(self, 1, runner.kernel())
                .needs_layout(root, offer)
                .map_err(|e| e.to_string())?
            {
                measure::layout!(self, 2, runner.kernel_mut())
                    .compute_layout(root, offer)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    #[inline(always)]
    pub(super) fn publication_layout(&mut self) -> Result<(), String> {
        // The selected drawing engine collects layout effects before pumping its drawers.
        #[cfg(all(exact_canvas_draw, exact_app_calls))]
        if self.draw_surfaces.is_some() {
            return self.layout_input();
        }
        self.layout()
    }
}

impl<S: Answering> Interim<S> {
    pub(super) fn scroll_layout_input(&mut self) -> Result<(), String> {
        #[cfg(exact_native)]
        if let Some(runner) = &self.runner {
            let viewport = self.viewport;
            let stamp = (runner.kernel().layout_stamp(), viewport);
            if self.at.native_layout == Some(stamp) {
                let offer = Offer::definite(viewport.width, viewport.height);
                let mut dirty = false;
                for root in runner.roots() {
                    #[cfg(debug_assertions)]
                    count(&self.at.scroll_work, 1);
                    dirty |= runner
                        .kernel()
                        .needs_layout(root, offer)
                        .map_err(|e| e.to_string())?;
                }
                if !dirty {
                    #[cfg(debug_assertions)]
                    count(&self.at.scroll_work, 0);
                    return Ok(());
                }
            }
        }
        self.layout_input()?;
        #[cfg(exact_native)]
        if let Some(runner) = &self.runner {
            self.at.native_layout = Some((runner.kernel().layout_stamp(), self.viewport));
        }
        Ok(())
    }

    /// Finish a selected report's layout before reading its scene.
    #[doc(hidden)]
    pub fn image_report_scene<R>(
        &mut self,
        read: impl FnOnce(&Kernel, &Self) -> R,
    ) -> Result<R, String> {
        let result = self.scroll_layout_input();
        self.effects();
        result?;
        self.image_read(|kernel, _, _| read(kernel, self))
            .ok_or_else(|| "open the image app before taking its scene".into())
    }
}

mod measure {
    #[cfg(debug_assertions)]
    macro_rules! layout {
        ($owner:expr, $column:expr, $read:expr) => {{
            count(&$owner.at.scroll_work, $column);
            $read
        }};
    }
    #[cfg(not(debug_assertions))]
    macro_rules! layout {
        ($owner:expr, $column:expr, $read:expr) => {
            $read
        };
    }
    pub(super) use layout;
}

#[cfg(debug_assertions)]
pub(super) fn count(work: &std::cell::Cell<[usize; 5]>, column: usize) {
    let mut counts = work.get();
    counts[column] += 1;
    work.set(counts);
}
