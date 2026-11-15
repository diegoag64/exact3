//! The kernel asks the host only while the engine is handling a host call.
use super::*;
use exact_kernel::{AxisOffer, Offer, TextMeasureRequest, TextMeasurer, TextMetrics};
pub(super) fn valid(v: Viewport) -> bool {
    [v.width, v.height, v.font]
        .into_iter()
        .all(|n| n.is_finite() && n > 0.)
}
pub(super) struct Measure(pub std::rc::Rc<dyn Platform>);
impl TextMeasurer for Measure {
    fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
        let text: String = r.runs.iter().map(|r| r.text.as_ref()).collect();
        let width = match r.width {
            AxisOffer::Definite(w) => w,
            AxisOffer::MinContent => 0.,
            AxisOffer::MaxContent => f32::INFINITY,
        };
        let m = self.0.measure(&text, r.runs[0].style.font_size, width);
        TextMetrics {
            width: m.width,
            height: m.height,
            first_baseline: Some(m.baseline),
            pending: false,
        }
    }
}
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
