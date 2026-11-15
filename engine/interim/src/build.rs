//! Source-backed construction and edits are reachable only through `new`.
use super::*;
use exact_kernel::{
    AxisOffer, MonospaceMeasurer, TextMeasureRequest, TextMeasurer, TextRun, TextStyle,
};
pub const DEFAULT_VIEWPORT: Viewport = Viewport {
    width: 390.,
    height: 844.,
    font: 17.,
};
struct Monospace;
impl Platform for Monospace {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let mut style = TextStyle::from_style(&Default::default());
        style.font_size = size;
        let runs = [TextRun::new(text, style)];
        let request = TextMeasureRequest {
            runs: &runs,
            paragraph: exact_kernel::text::Paragraph::from_style(&Default::default()),
            width: if width == 0. {
                AxisOffer::MinContent
            } else if width.is_finite() {
                AxisOffer::Definite(width)
            } else {
                AxisOffer::MaxContent
            },
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        };
        let m = MonospaceMeasurer::default().measure(&request);
        Metrics {
            width: m.width,
            height: m.height,
            baseline: m.first_baseline.unwrap_or(0.),
        }
    }
}
impl Interim {
    /// Compile `app.contract` with its design; nothing runs until the first open.
    pub fn new(app: &Path, session: u64) -> Result<Self, String> {
        let (plan, map) = contract::compile_path_mapped(app).map_err(|e| e.to_string())?;
        let mut engine = Self::planned(plan, session, Box::new(Monospace), DEFAULT_VIEWPORT)?;
        engine.app = app
            .parent()
            .ok_or("name the app's app.contract")?
            .to_path_buf();
        engine.map = Some(map);
        engine.edit = Some(edit);
        Ok(engine)
    }
}
fn edit(me: &mut Interim, name: String, value: String) -> Result<Answered, Verdict> {
    let edit = contract::forma_params::edit_design_token(
        &me.app.join("app.contract"),
        &name,
        &value,
        |plan, map| {
            me.runner
                .as_mut()
                .ok_or("open the app before editing")?
                .replace_design_plan(plan.clone())
                .map_err(|e| format!("{e:?}"))?;
            (me.plan, me.map) = (plan, Some(map));
            Ok(())
        },
    )
    .map_err(|_| Verdict::AppRefused)?;
    Ok(Answered::Texts(edit.changed_lines()))
}
