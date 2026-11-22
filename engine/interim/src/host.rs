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
            let _ = runner;
            self.native_blocks()?;
            self.runner.as_mut().expect("native layout has a runner")
        };
        for root in runner.roots() {
            let v = self.viewport;
            let offer = Offer::definite(v.width, v.height);
            if runner
                .kernel()
                .needs_layout(root, offer)
                .map_err(|e| e.to_string())?
            {
                runner
                    .kernel_mut()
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
