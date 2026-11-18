use super::*;

#[derive(Clone, Copy)]
pub(super) struct Units(f64);

impl Units {
    pub fn new(context: Context) -> Self {
        Self(context.quantum.numerator as f64 / context.quantum.denominator as f64)
    }

    pub fn px(self, node: &Node, value: Length) -> Result<f32, Diagnostic> {
        let px = (value as f64 * self.0) as f32;
        if px.is_finite() {
            Ok(px)
        } else {
            Err(invalid(node, px))
        }
    }

    pub fn dimension(self, node: &Node, px: f32) -> Result<Length, Diagnostic> {
        if px < 0.0 {
            return Err(invalid(node, px));
        }
        self.offset(node, px)
    }

    pub fn offset(self, node: &Node, px: f32) -> Result<Length, Diagnostic> {
        let ticks = (f64::from(px) / self.0).floor();
        if !ticks.is_finite() || ticks < Length::MIN as f64 || ticks >= Length::MAX as f64 {
            return Err(invalid(node, px));
        }
        Ok(ticks as Length)
    }

    pub fn optional_offset(self, node: &Node, px: Option<f32>) -> Result<Extent, Diagnostic> {
        px.map(|px| self.offset(node, px)).transpose()
    }
}

fn invalid(node: &Node, px: f32) -> Diagnostic {
    Diagnostic::at(
        node,
        "invalid-grid-geometry",
        format!("use representable grid lengths, got {px} CSS px"),
    )
}
