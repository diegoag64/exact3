//! The web disposition of every generated property, shared by static and
//! live projection. Attribute rows name their value printer and element scope.
use crate::expr::{lower, Scope};
use exact_kernel::{PropId, PropValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Printer {
    String,
    Number,
    Boolean,
    Presence,
    Tokens,
    Reference,
    References,
    Image,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Any,
    Input,
    FormControl,
    Value,
    Button,
    Dialog,
    Image,
    Link,
    Svg(&'static str),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Attribute(&'static str, Printer, Target),
    List(&'static str, Printer),
    Text,
    Element,
    Route,
    Typography,
    Metadata(&'static str),
    Behaviour(&'static str),
    NotYet(&'static str),
}

#[rustfmt::skip]
pub(crate) const fn disposition(id: PropId) -> Disposition {
    use Disposition::*;
    use PropId as P;
    match id {
        P::Id => Attribute("id", Printer::String, Target::Any),
        P::TestId => Attribute("data-testid", Printer::String, Target::Any),
        P::Title => Attribute("title", Printer::String, Target::Any),
        P::Lang => Attribute("lang", Printer::String, Target::Any),
        P::AccessibilityRole => Attribute("role", Printer::String, Target::Any),
        P::AccessibilityLabel => Attribute("aria-label", Printer::String, Target::Any),
        P::AccessibilityHint => Attribute("aria-description", Printer::String, Target::Any),
        P::AccessibilityValueText => Attribute("aria-valuetext", Printer::String, Target::Any),
        P::AccessibilityLive => Attribute("aria-live", Printer::String, Target::Any),
        P::AccessibilityPressed => Attribute("aria-pressed", Printer::String, Target::Any),
        P::AccessibilityHasPopup => Attribute("aria-haspopup", Printer::String, Target::Any),
        P::AccessibilityCurrent => Attribute("aria-current", Printer::String, Target::Any),
        P::AccessibilityInvalid => Attribute("aria-invalid", Printer::String, Target::Any),
        P::AccessibilityOrientation => Attribute("aria-orientation", Printer::String, Target::Any),
        P::AccessibilitySort => Attribute("aria-sort", Printer::String, Target::Any),
        P::AccessibilityValueNow => Attribute("aria-valuenow", Printer::String, Target::Any),
        P::AccessibilityValueMin => Attribute("aria-valuemin", Printer::String, Target::Any),
        P::AccessibilityValueMax => Attribute("aria-valuemax", Printer::String, Target::Any),
        P::AccessibilityKeyShortcuts => Attribute("aria-keyshortcuts", Printer::Tokens, Target::Any),
        P::Popover => Attribute("popover", Printer::String, Target::Any),
        P::AccessibilityChecked => Attribute("aria-checked", Printer::Boolean, Target::Any),
        P::AccessibilitySelected => Attribute("aria-selected", Printer::Boolean, Target::Any),
        P::AccessibilityExpanded => Attribute("aria-expanded", Printer::Boolean, Target::Any),
        P::AccessibilityDisabled => Attribute("aria-disabled", Printer::Boolean, Target::Any),
        P::AccessibilityBusy => Attribute("aria-busy", Printer::Boolean, Target::Any),
        P::AccessibilityElementsHidden => Attribute("aria-hidden", Printer::Boolean, Target::Any),
        P::AccessibilityModal => Attribute("aria-modal", Printer::Boolean, Target::Any),
        P::AccessibilityRequired => Attribute("aria-required", Printer::Boolean, Target::Any),
        P::AccessibilityAtomic => Attribute("aria-atomic", Printer::Boolean, Target::Any),
        P::AccessibilityControls => Attribute("aria-controls", Printer::References, Target::Any),
        P::AccessibilityDescribedBy => Attribute("aria-describedby", Printer::References, Target::Any),
        P::AccessibilityLabelledBy => Attribute("aria-labelledby", Printer::References, Target::Any),
        P::AccessibilityActiveDescendant => Attribute("aria-activedescendant", Printer::Reference, Target::Any),
        P::Popovertarget => Attribute("popovertarget", Printer::Reference, Target::Button),
        P::Commandfor => Attribute("commandfor", Printer::Reference, Target::Button),
        P::Popovertargetaction => Attribute("popovertargetaction", Printer::String, Target::Button),
        P::Command => Attribute("command", Printer::String, Target::Button),
        P::Closedby => Attribute("closedby", Printer::String, Target::Dialog),
        P::Inert => Attribute("inert", Printer::Presence, Target::Any),
        P::Autofocus => Attribute("autofocus", Printer::Presence, Target::Any),
        P::Disabled => Attribute("disabled", Printer::Presence, Target::FormControl),
        P::Checked => Attribute("checked", Printer::Presence, Target::Input),
        P::Multiple => Attribute("multiple", Printer::Presence, Target::Input),
        P::TabIndex => Attribute("tabindex", Printer::Number, Target::Any),
        P::AccessibilityHeadingLevel => Attribute("aria-level", Printer::Number, Target::Any),
        P::AccessibilityPosInSet => Attribute("aria-posinset", Printer::Number, Target::Any),
        P::AccessibilitySetSize => Attribute("aria-setsize", Printer::Number, Target::Any),
        P::ImageSource => Attribute("src", Printer::Image, Target::Image),
        P::Placeholder => Attribute("placeholder", Printer::String, Target::Input),
        P::Value => Attribute("value", Printer::String, Target::Value),
        P::Type => Attribute("type", Printer::String, Target::FormControl),
        P::InputMode => Attribute("inputmode", Printer::String, Target::Input),
        P::Autocapitalize => Attribute("autocapitalize", Printer::String, Target::Input),
        P::Autocorrect => Attribute("autocorrect", Printer::String, Target::Input),
        P::Spellcheck => Attribute("spellcheck", Printer::String, Target::Input),
        P::Accept => Attribute("accept", Printer::String, Target::Input),
        P::Min => Attribute("min", Printer::String, Target::Input),
        P::Max => Attribute("max", Printer::String, Target::Value),
        P::Step => Attribute("step", Printer::String, Target::Input),
        P::EnterKeyHint => Attribute("enterkeyhint", Printer::String, Target::Input),
        P::Autocomplete => Attribute("autocomplete", Printer::String, Target::Input),
        P::Name => Attribute("name", Printer::String, Target::Input),
        P::Rows => Attribute("rows", Printer::Number, Target::Input),
        P::Maxlength => Attribute("maxlength", Printer::Number, Target::Input),
        P::Target => NotYet("anchor browsing contexts need navigation reference cases"),
        P::Rel => NotYet("anchor token-list properties need navigation reference cases"),
        P::Href => Attribute("href", Printer::String, Target::Link),
        P::ViewBox => Attribute("viewBox", Printer::String, Target::Svg("svg symbol marker pattern")),
        P::PreserveAspectRatio => Attribute("preserveAspectRatio", Printer::String, Target::Svg("svg symbol image marker pattern")),
        P::Points => Attribute("points", Printer::String, Target::Svg("polyline polygon")),
        P::D => Attribute("d", Printer::String, Target::Svg("path")),
        P::X1 => Attribute("x1", Printer::String, Target::Svg("line linearGradient")),
        P::X2 => Attribute("x2", Printer::String, Target::Svg("line linearGradient")),
        P::Y1 => Attribute("y1", Printer::String, Target::Svg("line linearGradient")),
        P::Y2 => Attribute("y2", Printer::String, Target::Svg("line linearGradient")),
        P::Fx => Attribute("fx", Printer::String, Target::Svg("radialGradient")),
        P::Fy => Attribute("fy", Printer::String, Target::Svg("radialGradient")),
        P::Fr => Attribute("fr", Printer::String, Target::Svg("radialGradient")),
        P::GradientUnits => Attribute("gradientUnits", Printer::String, Target::Svg("linearGradient radialGradient")),
        P::GradientTransform => Attribute("gradientTransform", Printer::String, Target::Svg("linearGradient radialGradient")),
        P::SpreadMethod => Attribute("spreadMethod", Printer::String, Target::Svg("linearGradient radialGradient")),
        P::Offset => Attribute("offset", Printer::String, Target::Svg("stop")),
        P::ClipPathUnits => Attribute("clipPathUnits", Printer::String, Target::Svg("clipPath")),
        P::TextX => Attribute("x", Printer::String, Target::Svg("text tspan")),
        P::TextY => Attribute("y", Printer::String, Target::Svg("text tspan")),
        P::TextDx => Attribute("dx", Printer::String, Target::Svg("text tspan")),
        P::TextDy => Attribute("dy", Printer::String, Target::Svg("text tspan")),
        P::MarkerWidth => Attribute("markerWidth", Printer::String, Target::Svg("marker")),
        P::MarkerHeight => Attribute("markerHeight", Printer::String, Target::Svg("marker")),
        P::RefX => Attribute("refX", Printer::String, Target::Svg("marker")),
        P::RefY => Attribute("refY", Printer::String, Target::Svg("marker")),
        P::Orient => Attribute("orient", Printer::String, Target::Svg("marker")),
        P::MarkerUnits => Attribute("markerUnits", Printer::String, Target::Svg("marker")),
        P::MaskUnits => Attribute("maskUnits", Printer::String, Target::Svg("mask")),
        P::MaskContentUnits => Attribute("maskContentUnits", Printer::String, Target::Svg("mask")),
        P::PatternUnits => Attribute("patternUnits", Printer::String, Target::Svg("pattern")),
        P::PatternContentUnits => Attribute("patternContentUnits", Printer::String, Target::Svg("pattern")),
        P::PatternTransform => Attribute("patternTransform", Printer::String, Target::Svg("pattern")),
        P::FilterUnits => Attribute("filterUnits", Printer::String, Target::Svg("filter")),
        P::PrimitiveUnits => Attribute("primitiveUnits", Printer::String, Target::Svg("filter")),
        P::PathLength => Attribute("pathLength", Printer::Number, Target::Svg("path circle ellipse rect line polyline polygon")),
        P::Text => Text,
        P::SemanticTag => Element,
        P::NavigationKey => Route,
        P::NavigationBack => Route,
        P::FontShorthand => Typography,
        P::HeadCanonical | P::HeadDescription | P::HeadEdited | P::HeadImage | P::HeadRobots |
        P::HeadStatus | P::HeadTitle | P::InteractiveWidget | P::ViewportFit => Metadata("document metadata needs a head-output seam"),
        P::ColSpan | P::Dataset | P::NativeId | P::RowSpan | P::Sandbox |
        P::Scope | P::Src => NotYet("this element or compound value needs its browser cases"),
        P::Virtualized => List("data-exact-list", Printer::Boolean),
        P::EstimatedItemHeight => List("data-exact-estimate", Printer::Number),
        P::ReachMargin => List("data-exact-margin", Printer::String),
        P::ShowsScrollIndicator | P::Selectable | P::GroupedRowSeparator | P::Focusable | P::Editable |
        P::ScrollLocked | P::NativeViewModuleName | P::NativeViewProps | P::ScrollTop |
        P::ScrollFollowEnd | P::KeyboardDismissMode | P::ContextTarget | P::BackgroundMaterial | P::RetainFocus |
        P::SwipeIndicator | P::ScrollLeft | P::NavigationPresentation | P::EmojiPicker | P::ContextMagnify |
        P::SwipeContent | P::SwipeLeading | P::SwipeTrailing | P::Destructive | P::NavigationSource |
        P::NavigationDetent | P::ToolbarPlacement | P::HeightDragFor | P::TransformDragFor | P::ReorderFor |
        P::ListItemKey | P::EstimatedItemWidth | P::InitialItemCount | P::NavigationScroll |
        P::NavigationSplit | P::Hatch | P::ScrollRestoration | P::ScrollStart | P::Poster |
        P::Autoplay | P::Controls | P::Loop | P::Muted | P::Preload |
        P::Playsinline | P::Crossorigin | P::Controlslist | P::Disablepictureinpicture | P::Disableremoteplayback |
        P::Volume | P::PlaybackRate | P::CurrentTime | P::Paused | P::PreservesPitch |
        P::AllowsPictureInPicturePlayback | P::CanStartPictureInPictureAutomaticallyFromInline | P::EntersFullScreenWhenPlaybackBegins | P::ExitsFullScreenWhenPlaybackEnds | P::ShowsTimecodes |
        P::AllowsVideoFrameAnalysis | P::RequiresLinearPlayback | P::PreferredPeakBitRate | P::PreferredForwardBufferDuration | P::AutomaticallyWaitsToMinimizeStalling |
        P::PreventsDisplaySleepDuringVideoPlayback | P::PlaybackVisibilityThreshold | P::Markup | P::Action | P::ScrollDocument |
        P::Refreshing | P::BitmapWidth | P::BitmapHeight | P::Fe | P::In |
        P::In2 | P::Result | P::StdDeviation | P::FeDx | P::FeDy |
        P::Operator | P::K1 | P::K2 | P::K3 | P::K4 |
        P::Mode | P::Values | P::EdgeMode | P::FeRadius | P::TableValues |
        P::Slope | P::Intercept | P::Amplitude | P::Exponent | P::BaseFrequency |
        P::NumOctaves | P::Seed | P::StitchTiles | P::FeScale | P::XChannelSelector |
        P::YChannelSelector | P::FeOrder | P::KernelMatrix | P::Divisor | P::Bias |
        P::TargetX | P::TargetY | P::PreserveAlpha | P::SurfaceScale | P::DiffuseConstant |
        P::SpecularConstant | P::SpecularExponent | P::Azimuth | P::Elevation | P::LightX |
        P::LightY | P::LightZ | P::PointsAtX | P::PointsAtY | P::PointsAtZ |
        P::LimitingConeAngle | P::GlassGroup | P::ButtonStyle | P::SymbolEffectValue | P::ListStyle |
        P::SharedElement | P::ContextPopover | P::ContextPreview | P::ReorderGroup | P::FocusGuide |
        P::MediaTitle | P::MediaArtist | P::MediaAlbum | P::MediaArtwork | P::SeekbackwardOffset |
        P::SeekforwardOffset | P::ColorSpace | P::ColorType | P::StatusBarStyle | P::StatusBarAnimation |
        P::NavigationBar | P::IntersectMargin | P::MenuPlacement | P::MenuRemove | P::ListRows |
        P::DisabledStyled | P::NavigationGrabber | P::Wakelock | P::MidiInputs | P::NavigationInitialDetent |
        P::Datetime | P::TimeFormat | P::Start | P::End | P::TextReservation |
        P::Decorations | P::DecorationStyles | P::AlertPart | P::DefaultSurface | P::GroupedAction |
        P::Partition | P::AppleAllowsBackForwardNavigationGestures | P::AppleAllowsMagnification | P::AppleInactiveSchedulingPolicy | P::Atoms |
        P::AtomStyles | P::AtomFaces | P::Orientationlock | P::KeepMounted |
        P::MenuKeys | P::ParagraphDirs | P::NavigationHistory | P::ReturnPresses | P::SystemBarsHidden |
        P::SvgRelativeFontWeight | P::MenuOrder | P::GlassInteractive | P::Tip | P::TipMessage |
        P::TipImage | P::TipDone => Behaviour("this property needs host behaviour beyond an HTML attribute"),
    }
}

pub(crate) fn is_presence(id: PropId) -> bool {
    matches!(
        disposition(id),
        Disposition::Attribute(_, Printer::Presence, _)
    )
}

pub(crate) fn accepts(target: Target, tag: &str, namespace: &str) -> bool {
    match target {
        Target::Any => true,
        Target::Input => matches!(tag, "input" | "textarea"),
        Target::FormControl => matches!(tag, "input" | "textarea" | "button" | "select"),
        Target::Value => matches!(tag, "input" | "textarea" | "progress"),
        Target::Button => matches!(tag, "button" | "input"),
        Target::Dialog => tag == "dialog",
        Target::Image => tag == "img",
        Target::Link => matches!(tag, "a" | "use" | "image"),
        Target::Svg(tags) => {
            namespace == super::nodes::SVG && tags.split_ascii_whitespace().any(|t| t == tag)
        }
    }
}

fn row(id: PropId, tag: &str, namespace: &str) -> Result<(&'static str, Printer), String> {
    match disposition(id) {
        Disposition::List(name, printer)
            if matches!(tag, "div" | "ul" | "ol") && namespace == super::nodes::HTML =>
        {
            Ok((name, printer))
        }
        Disposition::Attribute(name, printer, target) if accepts(target, tag, namespace) => {
            Ok((name, printer))
        }
        Disposition::Attribute(..) => Err(format!(
            "property {} is not supported on {tag}; use its declared element",
            id.name()
        )),
        Disposition::Behaviour(why) | Disposition::NotYet(why) | Disposition::Metadata(why) => {
            Err(format!("property {} projection: {why}", id.name()))
        }
        _ => Err(format!(
            "property {} needs its structural projection",
            id.name()
        )),
    }
}

pub(crate) fn attribute(
    id: PropId,
    value: &PropValue,
    tag: &str,
    namespace: &str,
    ids: &[String],
) -> Result<String, String> {
    let (name, printer) = row(id, tag, namespace)?;
    let bad = || format!("property {} needs a {printer:?} value", id.name());
    let text = match printer {
        Printer::Presence => {
            return match value.as_bool() {
                Some(true) => Ok(format!(" {name}")),
                Some(false) => Ok(String::new()),
                None => Err(bad()),
            }
        }
        Printer::Boolean => value.as_bool().ok_or_else(bad)?.to_string(),
        Printer::Number => match value {
            PropValue::Int(n) => n.to_string(),
            PropValue::Float(n) if n.is_finite() => n.to_string(),
            _ => return Err(bad()),
        },
        _ => value.as_str().ok_or_else(bad)?.to_string(),
    };
    references(id, printer, &text, ids)?;
    if printer == Printer::Image && text.starts_with("symbol:") {
        return Err("imageSource symbol needs a symbol asset; use a browser image URL".into());
    }
    let text = if printer == Printer::Tokens {
        text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        text
    };
    Ok(format!(" {name}=\"{}\"", super::escape(&text)))
}

fn references(id: PropId, printer: Printer, text: &str, ids: &[String]) -> Result<(), String> {
    if matches!(printer, Printer::Reference | Printer::References) {
        let names: Vec<_> = text.split_ascii_whitespace().collect();
        if printer == Printer::Reference && names.len() > 1 {
            return Err(format!("property {} needs one id", id.name()));
        }
        for name in names {
            if ids.iter().filter(|id| id.as_str() == name).count() != 1 {
                return Err(format!("property {} references unresolved or duplicate id {name}; give exactly one element that id", id.name()));
            }
        }
    }
    Ok(())
}

/// A live row uses native attribute semantics too. `null` removes a presence
/// attribute, while false ARIA states remain the string `false`.
pub(crate) fn expression(
    plan: &exact_plan::Plan,
    id: PropId,
    value: &str,
    tag: &str,
    namespace: &str,
) -> Result<String, String> {
    if id == PropId::Href && namespace == super::nodes::HTML && crate::routes::enabled(plan) {
        return Err("routed href needs engine navigation input; use a route action until links are projected".into());
    }
    let (name, printer) = row(id, tag, namespace)?;
    if matches!(printer, Printer::Reference | Printer::References) {
        let text: String = serde_json::from_str(value)
            .map_err(|_| "id references need a constant target; author a stable id")?;
        let mut ids = vec![];
        for node in plan.nodes.iter() {
            for binding in
                node.bindings.iter().map(|b| plan.binding(b)).filter(|b| {
                    b.kind == exact_plan::BindingKind::Prop && b.id == PropId::Id as u16
                })
            {
                let lowered = lower(plan, binding.expr, &Scope::default())?;
                if let Ok(name) = serde_json::from_str::<String>(&lowered) {
                    if text.split_ascii_whitespace().any(|target| target == name)
                        && (node.arm.is_some()
                            || crate::admission::repeated(plan, node.parent, node.arm))
                    {
                        return Err(format!("id reference {name} needs one unconditional target outside repeated rows"));
                    }
                    ids.push(name);
                }
            }
        }
        references(id, printer, &text, &ids)?;
    }
    let value = if printer == Printer::Presence {
        match value {
            "true" => "\"\"".into(),
            "false" => "null".into(),
            _ => format!("({value}?\"\":null)"),
        }
    } else if printer == Printer::Tokens {
        match serde_json::from_str::<String>(value) {
            Ok(text) => {
                crate::resource::quote(&text.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
            }
            Err(_) => format!("String({value}).trim().split(/\\s+/).join(' ')"),
        }
    } else if printer == Printer::Image {
        let source: String =
            serde_json::from_str(value).map_err(|_| "imageSource needs a constant browser URL")?;
        if source.starts_with("symbol:") {
            return Err("imageSource symbol needs a symbol asset; use a browser image URL".into());
        }
        value.into()
    } else {
        value.into()
    };
    // Keep the established value/type spelling so unused features cost no bytes.
    let name = if matches!(name, "value" | "type") {
        name.into()
    } else if name.contains('-') {
        format!("'{name}'")
    } else {
        name.into()
    };
    Ok(format!("{name}:{value}"))
}
