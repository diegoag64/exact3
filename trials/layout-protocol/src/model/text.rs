use super::*;
use exact_kernel::{
    AxisOffer, Hyphens, TextBoxEdge, TextBoxTrim, TextMeasureRequest, TextMetrics, TextOverflow,
    TextRun,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Probe {
    Minimum,
    Ideal,
    Block(Length),
    Last(Length),
    Unclamped(Length),
    Prefix(Length),
    Ellipsis,
}

pub(super) type MetricKey = (*const Node, u64, u64, Ratio, Probe);

impl<'tree> Pass<'tree, '_> {
    fn text_metrics(
        &mut self,
        node: &'tree Node,
        text: &Text,
        context: Context,
        probe: Probe,
    ) -> Result<TextMetrics, Diagnostic> {
        if !node.children.is_empty() || text.paragraph.text_box_trim != TextBoxTrim::None {
            return Err(Diagnostic::at(
                node,
                "unsupported-text",
                "use a plain paragraph leaf without text-box trimming",
            ));
        }
        if text.paragraph.hyphens == Hyphens::Auto {
            return Err(Diagnostic::at(
                node,
                "hyphenation-needs-provider-and-language",
                "use manual hyphenation until the trial has a dictionary provider and language",
            ));
        }
        let key = (
            std::ptr::from_ref(node),
            node.subtree_stamp,
            context.environment,
            context.quantum,
            probe,
        );
        if let Some(&metrics) = self.text_metrics.get(&key) {
            self.provisional |= metrics.pending;
            return Ok(metrics);
        }

        let mut paragraph = text.paragraph.clone();
        let content = if probe == Probe::Ellipsis {
            "…"
        } else {
            &text.content
        };
        let width = match probe {
            Probe::Minimum | Probe::Ideal | Probe::Ellipsis => {
                paragraph.line_clamp = 0;
                paragraph.text_overflow = TextOverflow::Clip;
                if probe == Probe::Minimum {
                    AxisOffer::MinContent
                } else {
                    AxisOffer::MaxContent
                }
            }
            Probe::Block(width)
            | Probe::Last(width)
            | Probe::Unclamped(width)
            | Probe::Prefix(width) => {
                match probe {
                    Probe::Last(_) => {
                        // The trim-to-alphabetic measurement ends at the last baseline.
                        paragraph.text_box_trim = TextBoxTrim::TrimEnd;
                        paragraph.text_box_edge = TextBoxEdge::TextAlphabetic;
                    }
                    Probe::Unclamped(_) => paragraph.line_clamp = 0,
                    Probe::Prefix(_) => paragraph.line_clamp -= 1,
                    _ => {}
                }
                AxisOffer::Definite((width as f64 * quantum(context)) as f32)
            }
        };
        let runs = [TextRun::new(
            paragraph.hyphens.shown(content.into()),
            paragraph.strut.clone(),
        )];
        #[cfg(debug_assertions)]
        {
            self.work.node(node).text_calls += 1;
        }
        let metrics = self.text.measure(&TextMeasureRequest {
            runs: &runs,
            paragraph,
            width,
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        });
        self.provisional |= metrics.pending;
        self.text_metrics.insert(key, metrics);
        Ok(metrics)
    }

    pub(super) fn text_answer(
        &mut self,
        node: &'tree Node,
        text: &Text,
        q: Question,
    ) -> Result<Extent, Diagnostic> {
        let pixels = if q.axis == Axis::Inline {
            let probe = if q.kind == Kind::Minimum {
                Probe::Minimum
            } else {
                Probe::Ideal
            };
            self.text_metrics(node, text, q.context, probe)?.width
        } else {
            let range = q.cross.map_or(Range::up_to(None), Range::exact);
            let width = self.text_width(node, text, q.context, range)?;
            self.text_metrics(node, text, q.context, Probe::Block(width))?
                .height
        };
        Ok(Some(ticks(node, pixels, q.context)?))
    }

    fn text_width(
        &mut self,
        node: &'tree Node,
        text: &Text,
        context: Context,
        range: Range,
    ) -> Result<Length, Diagnostic> {
        if let Some(width) = range.singleton() {
            return Ok(width);
        }
        let natural = self.text_metrics(node, text, context, Probe::Ideal)?.width;
        Ok(range.clamp(ticks(node, natural, context)?))
    }

    pub(super) fn text_baselines(
        &mut self,
        node: &'tree Node,
        text: &Text,
        width: Length,
        height: Length,
        context: Context,
        raw: TextMetrics,
    ) -> Result<[Baseline; 2], Diagnostic> {
        let Some(first) = raw.first_baseline else {
            if raw.height == 0.0 {
                return Ok([synthetic(height); 2]);
            }
            return Err(Diagnostic::at(
                node,
                "text-baseline-unavailable",
                "supply a first baseline for visible lines",
            ));
        };
        let trimmed = self.text_metrics(node, text, context, Probe::Last(width))?;
        if trimmed.first_baseline != Some(first)
            || trimmed.height >= raw.height
            || trimmed.height < first
        {
            return Err(Diagnostic::at(
                node,
                "text-baseline-unavailable",
                "supply text metrics with alphabetic end trimming",
            ));
        }
        Ok([
            Baseline {
                distance: ticks(node, first, context)?,
                source: BaselineSource::Real,
            },
            Baseline {
                distance: ticks(node, trimmed.height, context)?,
                source: BaselineSource::Real,
            },
        ])
    }

    pub(super) fn text_kind(
        &mut self,
        node: &'tree Node,
        text: &Text,
        q: Evaluate,
    ) -> Result<(Extent, Option<[Baseline; 2]>), Diagnostic> {
        let raw = self.text_metrics(node, text, q.context, Probe::Block(q.inline))?;
        let height = ticks(node, raw.height, q.context)?;
        let baselines = self.text_baselines(node, text, q.inline, height, q.context, raw)?;
        Ok((Some(height), Some(baselines)))
    }

    pub(super) fn measure_text(
        &mut self,
        node: &'tree Node,
        text: &Text,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let context = offer.context;
        let range = offer.bounds(Axis::Inline);
        let width = self.text_width(node, text, context, range)?;
        let raw = self.text_metrics(node, text, context, Probe::Block(width))?;
        let natural = ticks(node, raw.height, context)?;
        let height = offer.bounds(Axis::Block).clamp(natural);
        let [first, last] = self.text_baselines(node, text, width, height, context, raw)?;
        let ink = self.text_ink(node, text, context, width, raw)?;
        let mut marks = Vec::new();
        if self.mode == Mode::Development {
            let min = self
                .text_metrics(node, text, context, Probe::Minimum)?
                .width;
            self.mark_minimum(
                node,
                Axis::Inline,
                width,
                ticks(node, min, context)?,
                &mut marks,
            );
            self.mark_minimum(node, Axis::Block, height, natural, &mut marks);
        }
        let mut fragment = self.finish(node, phase, [width, height], Vec::new(), [0; 2], marks)?;
        fragment.baselines = [first, last];
        fragment.visible_overflow.end = [width.max(ink), height.max(natural)];
        self.mark_overflow(node, &mut fragment);
        Ok(fragment)
    }

    fn text_ink(
        &mut self,
        node: &'tree Node,
        text: &Text,
        context: Context,
        width: Length,
        raw: TextMetrics,
    ) -> Result<Length, Diagnostic> {
        let ink = ticks(node, raw.width, context)?;
        let lines = text.paragraph.line_clamp;
        if (!text.clip && lines == 0) || raw.first_baseline.is_none() {
            return Ok(ink);
        }
        let ellipsis = text.paragraph.text_overflow == TextOverflow::Ellipsis;
        let hidden = ellipsis
            && lines > 0
            && self
                .text_metrics(node, text, context, Probe::Unclamped(width))?
                .height
                > raw.height;
        let glyph = if ellipsis && (hidden || ink > width) {
            ticks(
                node,
                self.text_metrics(node, text, context, Probe::Ellipsis)?
                    .width,
                context,
            )?
        } else {
            0
        };
        let prefix = if ink > width && lines > 1 {
            ticks(
                node,
                self.text_metrics(node, text, context, Probe::Prefix(width))?
                    .width,
                context,
            )?
        } else {
            0
        };
        Ok(ink.min(width).max(glyph).max(prefix))
    }
}

fn quantum(context: Context) -> f64 {
    context.quantum.numerator as f64 / context.quantum.denominator as f64
}

fn ticks(node: &Node, pixels: f32, context: Context) -> Result<Length, Diagnostic> {
    let measured = (f64::from(pixels) / quantum(context)).ceil();
    if !measured.is_finite() || pixels < 0.0 || measured >= Length::MAX as f64 {
        return Err(Diagnostic::at(
            node,
            "invalid-text-metrics",
            format!("supply a representable nonnegative extent, got {pixels}"),
        ));
    }
    Ok(measured as Length)
}
