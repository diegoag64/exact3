//! The web's disposition of every style row: the CSS property it prints as and
//! the printer its value reads through, or the reason it is not printed. One
//! exhaustive match over the generated `StyleId`, so a row the schema adds does
//! not compile here until it has a disposition (LLP 1177.010 W1). Lowering is
//! build-time: a constant style is static CSS text and costs no script
//! (LLP 1172.011 E10). The browser comparison over this table is
//! `web/tests/styles-browser.test.mjs`; its recorded verdicts are
//! `web/tests/styles-chrome.json`.

use contract_lower::{style_names::STYLE_NAMES, tags::AttrTarget};
use exact_kernel::{Dimension, RowValue, StyleId, StyleProps};

/// How a printed row's value becomes CSS text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Printer {
    /// The row's keyword, as the kernel names it (its CSS spelling).
    Keyword,
    /// A colour, or the keyword the row holds in place of one.
    Color,
    /// A unitless number.
    Number,
    /// A length the row holds in pixels.
    Px,
    /// A dimension: `auto`, pixels, a percentage or a viewport length.
    Length,
    /// CSS `line-height`, keeping its kind.
    LineHeight,
    /// Keyword bits: the zero keyword, or each set bit's keyword.
    Bits,
    /// The row's canonical CSS text.
    Text,
    /// A font stack handle, resolved against the plan's stacks.
    FontStack,
}

/// What the web does with one style row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// Printed through this printer, as the CSS property Contract authors it by.
    Print(Printer),
    /// Printing it would not reproduce what it does; the reason says what does.
    Behaviour(&'static str),
    /// Not printed yet; the reason says what printing it waits on.
    NotYet(&'static str),
}

const UNUSED: &str = "no census app binds it on the web; its printer comes with its browser cases";
const SVG: &str = "an SVG row; the web projects no SVG element";
const MOTION: &str = "motion the engine runs; a static page carries none";
const PRESS: &str = "a pressed look the host applies while a press is held";
const NATIVE: &str = "a native host's behaviour, with no CSS property";
const POPOVER: &str = "admitted on a popover only, which the web does not project yet";
const TINT: &str = "a symbol's or template image's tint, which the web draws with its accent";

/// The disposition of row `id`.
#[rustfmt::skip]
pub(crate) const fn disposition(id: StyleId) -> Disposition {
    use Disposition::*;
    use Printer::*;
    use StyleId as S;
    match id {
        S::Display | S::BoxSizing | S::Appearance | S::PositionType | S::FlexDirection | S::FlexWrap | S::JustifyContent
        | S::AlignItems | S::AlignSelf | S::OverflowX | S::OverflowY | S::ObjectFit | S::ColorScheme | S::TouchAction
        | S::TextAlign | S::FontStyle | S::WhiteSpace | S::OverflowWrap | S::Hyphens | S::BorderStyleTop
        | S::BorderStyleRight | S::BorderStyleBottom | S::BorderStyleLeft => Print(Keyword),
        S::TextColor | S::BackgroundColor | S::AccentColor | S::BorderColorTop | S::BorderColorRight
        | S::BorderColorBottom | S::BorderColorLeft => Print(Color),
        S::FlexGrow | S::FlexShrink | S::FontWeight => Print(Number),
        S::FontSize | S::LetterSpacing | S::RowGap | S::ColumnGap | S::BorderWidthTop | S::BorderWidthRight
        | S::BorderWidthBottom | S::BorderWidthLeft => Print(Px),
        S::Width | S::Height | S::MinWidth | S::MinHeight | S::MaxWidth | S::MaxHeight | S::FlexBasis | S::Top
        | S::Right | S::Bottom | S::Left | S::PaddingTop | S::PaddingRight | S::PaddingBottom | S::PaddingLeft
        | S::MarginTop | S::MarginRight | S::MarginBottom | S::MarginLeft | S::BorderRadiusTopLeft
        | S::BorderRadiusTopRight | S::BorderRadiusBottomRight | S::BorderRadiusBottomLeft => Print(Length),
        S::LineHeight => Print(LineHeight),
        S::FontVariantNumeric => Print(Bits),
        S::CornerShape => Print(Text),
        S::FontFamily => Print(FontStack),

        S::TintColor => Behaviour(TINT),
        S::PositionArea => NotYet(POPOVER),
        S::Transition | S::Animation | S::ExitAnimation | S::LayoutTransition | S::DragTimeline | S::TranslateVelocity => Behaviour(MOTION),
        S::PressScale | S::PressOpacity | S::PressOpacityTo | S::PressBackgroundColor | S::PressColor | S::PressHaptic => Behaviour(PRESS),
        S::HoverEffect | S::ScrollEdgeEffect | S::SmartInvert | S::ContentTransition | S::GlassTint | S::TintAdjustment
        | S::ControlSize | S::ControlCornerStyle | S::SymbolRendering | S::SymbolPalette | S::SymbolValue
        | S::SymbolEffect | S::Mode | S::SafeArea | S::LocalInsetTop | S::LocalInsetRight | S::LocalInsetBottom
        | S::LocalInsetLeft | S::HitSlopTop | S::HitSlopRight | S::HitSlopBottom | S::HitSlopLeft => Behaviour(NATIVE),
        S::Fill | S::Stroke | S::StrokeWidth | S::StrokeLinecap | S::StrokeLinejoin | S::StrokeMiterlimit
        | S::StrokeDasharray | S::StrokeDashoffset | S::FillOpacity | S::StrokeOpacity | S::FillRule | S::Cx | S::Cy
        | S::R | S::X | S::Y | S::Rx | S::Ry | S::TransformBox | S::VectorEffect | S::StopColor | S::StopOpacity
        | S::PaintOrder | S::ClipRule | S::TextAnchor | S::DominantBaseline | S::MarkerStart | S::MarkerMid
        | S::MarkerEnd | S::SvgMask | S::MaskType | S::FloodColor | S::FloodOpacity | S::LightingColor
        | S::ColorInterpolationFilters => NotYet(SVG),
        S::AlignContent | S::AspectRatio | S::ZIndex | S::GridAutoFlow | S::GridTemplateColumns | S::GridTemplateRows
        | S::GridColumn | S::GridRow | S::JustifyItems | S::Direction | S::Opacity | S::BoxShadow | S::CaretColor
        | S::BackdropFilter | S::Translate | S::Scale | S::Rotate | S::TextDecorationLine | S::LineClamp
        | S::TextOverflow | S::OverscrollBehaviorX | S::OverscrollBehaviorY | S::FieldSizing | S::ScrollSnapType
        | S::ScrollSnapAlign | S::ClipPath | S::ScrollbarWidth | S::WrapFlow | S::ShapeOutside | S::ShapeMargin
        | S::InterpolateSize | S::ScrollBehavior | S::Transform | S::TransformOrigin | S::Visibility | S::PointerEvents
        | S::Filter | S::MixBlendMode | S::Isolation | S::TextTransform | S::BackgroundImage | S::AnimationTimeline
        | S::AnimationRange | S::TimelineScope | S::TextShadow | S::MaskImage | S::TextStrokeWidth | S::TextStrokeColor
        | S::BackgroundClip | S::RotateAxis | S::TranslateZ | S::Perspective | S::PerspectiveOrigin
        | S::BackfaceVisibility | S::BackgroundAttachment | S::Cursor | S::Resize | S::UserSelect | S::Order
        | S::TextIndent | S::TranslatePercent | S::ColumnCount | S::ColumnWidth | S::ColumnFill | S::ColumnRuleWidth
        | S::ColumnRuleStyle | S::ColumnRuleColor | S::Widows | S::Orphans | S::BreakBefore | S::BreakAfter
        | S::BreakInside | S::DynamicRangeLimit | S::AnimationTrigger | S::ScrollPaddingTop | S::ScrollPaddingRight
        | S::ScrollPaddingBottom | S::ScrollPaddingLeft | S::Fit | S::TextBoxTrim | S::TextBoxEdge | S::OutlineStyle
        | S::TextWrapStyle | S::PlaceholderColor | S::PositionTryFallbacks | S::ScrollMarginTop | S::ScrollMarginRight
        | S::ScrollMarginBottom | S::ScrollMarginLeft | S::FontStretch | S::FontVariationSettings | S::FontOpticalSizing
        | S::Zoom | S::VerticalAlign | S::BaselineShift | S::FontSmoothing | S::BorderSpacing | S::FontVariantLigatures
        | S::OutlineWidth | S::OutlineColor | S::OutlineOffset | S::FontFeatureSettings | S::ScrollTimelineName
        | S::ScrollTimelineAxis | S::ViewTimelineName | S::ViewTimelineAxis | S::ViewTimelineInset | S::ScrollSnapStop
        | S::ImageRendering => NotYet(UNUSED),
    }
}

const fn printed() -> usize {
    let (mut at, mut count) = (0, 0);
    while at < StyleId::COUNT {
        if let Disposition::Print(..) = disposition(StyleId::ALL[at]) {
            count += 1;
        }
        at += 1;
    }
    count
}

/// The CSS property row `id` prints as: the one CSS name Contract authors for
/// that row alone (`STYLE_NAMES`), so the spelling is declared once.
const fn css_name(id: StyleId) -> &'static str {
    let mut at = 0;
    while at < STYLE_NAMES.len() {
        let (name, from, target) = &STYLE_NAMES[at];
        let css = matches!(from.as_bytes(), [b'c', b's', b's', b' ', ..]);
        if let AttrTarget::Styles([row]) = target {
            if css && *row as u8 == id as u8 {
                return name;
            }
        }
        at += 1;
    }
    panic!("a printed style row needs a CSS name in STYLE_NAMES")
}

/// Every printed row with its CSS property, in row order.
pub(crate) const STYLES: [(StyleId, &str, Printer); printed()] = {
    let mut rows = [(StyleId::Width, "", Printer::Length); printed()];
    let (mut at, mut row) = (0, 0);
    while at < StyleId::COUNT {
        if let Disposition::Print(printer) = disposition(StyleId::ALL[at]) {
            rows[row] = (StyleId::ALL[at], css_name(StyleId::ALL[at]), printer);
            row += 1;
        }
        at += 1;
    }
    rows
};

/// Row `id` of `style` as one declaration, `name:value;`. `plan` resolves a
/// font stack. A row the table does not print is refused by name.
pub(crate) fn declaration(
    style: &StyleProps,
    id: StyleId,
    plan: &exact_plan::Plan,
) -> Result<String, String> {
    let Disposition::Print(printer) = disposition(id) else {
        return Err(format!("style {} projection", id.name()));
    };
    Ok(format!(
        "{}:{};",
        css_name(id),
        value(style, id, printer, plan)?
    ))
}

fn value(
    style: &StyleProps,
    id: StyleId,
    printer: Printer,
    plan: &exact_plan::Plan,
) -> Result<String, String> {
    use exact_kernel::style::relative::Unit;
    if !style.mask.has(id) {
        return Ok("unset".into());
    }
    if let Some((relative, value)) = style.relative.get(id) {
        return Ok(match relative {
            Unit::Rem => format!("{value}rem"),
            Unit::Em => format!("{value}em"),
            Unit::Viewport(unit) => format!("{value}{}", unit.name()),
            Unit::TextStyle(_) => {
                let medium = exact_kernel::style::relative::MEDIUM;
                let rem = relative.px(value, medium, medium, 1., &Default::default()) / medium;
                format!("{rem}rem")
            }
            _ => return Err(format!("relative style {} projection", id.name())),
        });
    }
    let refused = || format!("style {} value projection", id.name());
    Ok(match (printer, style.get(id)) {
        (Printer::Keyword | Printer::Color, RowValue::Enum(keyword)) => keyword.into(),
        (Printer::Color, RowValue::ColorValue(color)) => {
            let mut css = String::new();
            exact_kernel::gradient::color_css(&mut css, color);
            css
        }
        (Printer::Number, RowValue::Number(n)) => format!("{n}"),
        (Printer::Px, RowValue::Number(n)) => format!("{n}px"),
        (Printer::Length, RowValue::Dimension(dimension)) => match dimension {
            Dimension::Auto => "auto".into(),
            Dimension::Points(n) => format!("{n}px"),
            Dimension::Percent(n) => format!("{n}%"),
            Dimension::Viewport(unit, n) => format!("{n}{}", unit.name()),
            _ => return Err(format!("dimension {} projection", id.name())),
        },
        (Printer::LineHeight, RowValue::LineHeight(line)) => line.css(),
        (Printer::Bits, RowValue::Number(bits)) => bits_text(id, bits).ok_or_else(refused)?,
        (Printer::Text, RowValue::CornerShape(shape)) => {
            let css = shape.css();
            if css.contains("-exact-") {
                return Err(format!("style {} value {css} has no CSS", id.name()));
            }
            css
        }
        (Printer::FontStack, RowValue::Number(handle)) => stack(plan, handle as usize)
            .ok_or_else(|| format!("style {} stack {handle} projection", id.name()))?,
        _ => return Err(refused()),
    })
}

/// Keyword bits as the row's keywords name them: the first is the zero value,
/// each later one a bit, lowest first.
fn bits_text(id: StyleId, bits: f64) -> Option<String> {
    let (names, bits) = (id.enum_names(), bits as u32);
    if bits == 0 {
        return names.first().map(|n| n.to_string());
    }
    let set = (0..32).filter(|bit| bits & (1 << bit) != 0);
    set.map(|bit| names.get(bit + 1).copied())
        .collect::<Option<Vec<_>>>()
        .map(|n| n.join(" "))
}

/// The CSS family list of the plan's stack `handle`. A family whose faces the
/// plan carries needs its font delivered, which the page does not yet do.
fn stack(plan: &exact_plan::Plan, handle: usize) -> Option<String> {
    use exact_plan::StackMemberKind as K;
    let row = plan.stacks.get(handle)?;
    let members = row.members.iter().map(|id| {
        let member = plan.stack_member(id);
        match (member.kind, member.family) {
            (K::Family, Some(family)) => {
                let family = &plan.families[family.0 as usize];
                family.faces.is_empty().then(|| {
                    let name = plan.str(family.name);
                    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
                })
            }
            (K::Family, None) => None,
            (kind, _) => Some(kind.name().to_string()),
        }
    });
    members.collect::<Option<Vec<_>>>().map(|m| m.join(","))
}
