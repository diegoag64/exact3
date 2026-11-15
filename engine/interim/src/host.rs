use super::*;
use exact_kernel::Offer;
impl Interim {
    pub(super) fn layout(&mut self) -> Result<(), String> {
        let Some(runner) = self.runner.as_mut() else {
            return Ok(());
        };
        if self.at.laid_out == Some(runner.kernel().epoch()) {
            return Ok(());
        }
        let result = runner
            .set_viewport(self.viewport.width as f64, self.viewport.height as f64)
            .and_then(|_| runner.set_root_font_size(self.viewport.font as f64));
        self.effects();
        result.map_err(|e| format!("{e:?}"))?;
        let runner = self.runner.as_mut().expect("layout has a runner");
        for root in runner.roots() {
            let v = self.viewport;
            runner
                .kernel_mut()
                .compute_layout(root, Offer::definite(v.width, v.height))
                .map_err(|e| e.to_string())?;
        }
        self.at.laid_out = Some(runner.kernel().epoch());
        Ok(())
    }
}
