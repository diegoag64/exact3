use exact_kernel::Kernel;

/// The browser measures and lays out text, so the kernel never asks this.
struct BrowserMeasures;

impl exact_kernel::TextMeasurer for BrowserMeasures {
    fn measure(&mut self, _: &exact_kernel::TextMeasureRequest<'_>) -> exact_kernel::TextMetrics {
        exact_kernel::TextMetrics::default()
    }
}

/// The browser's kernel. The browser lays out: the kernel builds its layout
/// engine's tree only if a layout is ever asked for, and links no text
/// measurer of its own (LLP 1047 §6).
pub(crate) fn browser_kernel() -> Kernel {
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    exact_kernel::style::wide::set_available(|wide| !wide.space.is_hdr());
    Kernel::on_demand(Box::new(BrowserMeasures))
}
