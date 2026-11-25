//! The web disposition of every generated property, shared by static and
//! live projection. Attribute rows name their value printer and element scope.
use crate::expr::{lower, Scope};
use crate::plan::Plan;
use exact_kernel::{PropId, PropValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Printer {
    String,
    Number,
    Boolean,
    Presence,
    InversePresence,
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
    Disableable,
    Field,
    Value,
    Button,
    Dialog,
    TableHeader,
    Image,
    Link,
    Svg(&'static str),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Attribute(&'static str, Printer, Target),
    List(&'static str, Printer),
    AtSite(&'static str, SiteValue),
    Text,
    Element,
    Route,
    Metadata(&'static str),
    Elsewhere(&'static str),
    Inert(&'static str),
    Behaviour(&'static str),
    NotYet(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SiteValue {
    GroupedSeparator,
}

impl SiteValue {
    fn present(
        self,
        plan: &Plan,
        site: usize,
        value: Option<bool>,
    ) -> Result<Option<String>, String> {
        match (self, value) {
            (Self::GroupedSeparator, Some(true)) => Ok(Some(crate::grouped::row(plan, site))),
            (Self::GroupedSeparator, Some(false)) => Ok(None),
            (Self::GroupedSeparator, None) => {
                Err("the grouped separator needs a literal Boolean".into())
            }
        }
    }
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
        P::Disabled => Attribute("disabled", Printer::Presence, Target::Disableable),
        P::Checked => Attribute("checked", Printer::Presence, Target::Input),
        P::Multiple => Attribute("multiple", Printer::Presence, Target::Input),
        P::TabIndex => Attribute("tabindex", Printer::Number, Target::Any),
        P::AccessibilityHeadingLevel => Attribute("aria-level", Printer::Number, Target::Any),
        P::AccessibilityPosInSet => Attribute("aria-posinset", Printer::Number, Target::Any),
        P::AccessibilitySetSize => Attribute("aria-setsize", Printer::Number, Target::Any),
        P::ImageSource => Attribute("src", Printer::Image, Target::Image),
        P::Loading => Attribute("loading", Printer::String, Target::Image),
        P::Fetchpriority => Attribute("fetchpriority", Printer::String, Target::Image),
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
        P::Autocomplete => Attribute("autocomplete", Printer::String, Target::Field),
        P::Name => Attribute("name", Printer::String, Target::FormControl),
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
        P::Markup => Elsewhere("constant reader pieces lower into ordinary child elements"),
        P::SemanticTag => Element,
        P::NavigationKey => Route,
        P::NavigationBack => Inert("browser history owns Back; the native bar hint emits no element"),
        P::FocusGuide => Inert("browser focus and activation own the web path; the native focus guide emits no element"),
        P::FontShorthand => Elsewhere("the compiler expands font shorthand into its style rows"),
        P::HeadCanonical | P::HeadDescription | P::HeadEdited | P::HeadImage | P::HeadRobots |
        P::HeadStatus | P::HeadTitle => Metadata("document metadata needs its supported head field projection"),
        P::ViewportFit | P::InteractiveWidget => Elsewhere("the standalone document owns viewport metadata"),
        P::AlertPart => Elsewhere("alert parts supply the dialog label and description"),
        P::NavigationBar => Inert("the browser presents the author's header, not a platform navigation bar"),
        P::NavigationScroll => Inert("the browser scrolls the author's document; no platform bar follows this scroller"),
        P::DisabledStyled => Inert("authored CSS owns disabled paint; the web adds no native dimming overlay"),
        P::Scope => Attribute("scope", Printer::String, Target::TableHeader),
        P::Editable => Attribute("readonly", Printer::InversePresence, Target::Input),
        P::Datetime | P::TimeFormat => Behaviour(super::nodes::TIME_REFUSAL),
        P::ColSpan | P::Dataset | P::NativeId | P::RowSpan | P::Sandbox |
        P::Src => NotYet("this element or compound value needs its browser cases"),
        P::Virtualized => List("data-exact-list", Printer::Boolean),
        P::EstimatedItemHeight => List("data-exact-estimate", Printer::Number),
        P::ReachMargin => List("data-exact-margin", Printer::String),
        P::ButtonStyle => Behaviour("buttonStyle needs platform button-style projection; use a native button with authored CSS"),
        P::Destructive => Behaviour("destructive needs menu or grouped-action styling; use an authored button color"),
        P::GroupedRowSeparator => AtSite(crate::grouped::ROW, SiteValue::GroupedSeparator),
        P::ListStyle => Attribute(crate::grouped::LIST, Printer::String, Target::Any),
        P::GroupedAction => Inert("the compiler's sheet places and colours the action as a button row"),
        P::ContextPopover => Behaviour("contextPopover needs a context-menu presenter with anchoring, focus and dismissal; use a button and showModal"),
        P::ContextPreview => Behaviour("contextPreview needs a context-menu preview controller; use authored dialog content"),
        P::ContextTarget => Behaviour("contextTarget needs a context-menu presenter; use a button and showModal"),
        P::ContextMagnify => Behaviour("contextMagnify needs native preview gesture ownership; use authored dialog content"),
        P::ToolbarPlacement => Behaviour("toolbarPlacement needs toolbar layout and overflow; use an authored header"),
        P::BackgroundMaterial => Behaviour("backgroundMaterial needs material and backdrop compositing; use an authored background-color"),
        P::SwipeContent => Behaviour("swipeContent needs a swipe-action presenter and gesture ownership; use explicit buttons"),
        P::SwipeLeading => Behaviour("swipeLeading needs a swipe-action presenter and gesture ownership; use explicit buttons"),
        P::SwipeTrailing => Behaviour("swipeTrailing needs a swipe-action presenter and gesture ownership; use explicit buttons"),
        P::MenuRemove => Behaviour("menuRemove needs a menu controller; use authored dialog buttons"),
        P::MenuKeys => Behaviour("menuKeys needs a menu keyboard controller; use authored dialog buttons"),
        P::MenuOrder => Behaviour("menuOrder needs a menu controller; use authored dialog buttons"),
        P::MenuPlacement => Inert("desktop menu placement retains the ordinary button on the web"),
        P::ShowsScrollIndicator | P::Selectable | P::Focusable |
        P::ScrollLocked | P::NativeViewModuleName | P::NativeViewProps | P::ScrollTop |
        P::ScrollFollowEnd | P::KeyboardDismissMode | P::RetainFocus |
        P::SwipeIndicator | P::ScrollLeft | P::NavigationPresentation | P::EmojiPicker | P::NavigationSource |
        P::NavigationDetent | P::HeightDragFor | P::TransformDragFor | P::ReorderFor |
        P::ListItemKey | P::EstimatedItemWidth | P::InitialItemCount |
        P::NavigationSplit | P::Hatch | P::ScrollRestoration | P::ScrollStart | P::Poster |
        P::Autoplay | P::Controls | P::Loop | P::Muted | P::Preload |
        P::Playsinline | P::Crossorigin | P::Controlslist | P::Disablepictureinpicture | P::Disableremoteplayback |
        P::Volume | P::PlaybackRate | P::CurrentTime | P::Paused | P::PreservesPitch |
        P::AllowsPictureInPicturePlayback | P::CanStartPictureInPictureAutomaticallyFromInline | P::EntersFullScreenWhenPlaybackBegins | P::ExitsFullScreenWhenPlaybackEnds | P::ShowsTimecodes |
        P::AllowsVideoFrameAnalysis | P::RequiresLinearPlayback | P::PreferredPeakBitRate | P::PreferredForwardBufferDuration | P::AutomaticallyWaitsToMinimizeStalling |
        P::PreventsDisplaySleepDuringVideoPlayback | P::PlaybackVisibilityThreshold |  P::Action | P::ScrollDocument |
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
        P::LimitingConeAngle | P::GlassGroup | P::SymbolEffectValue | P::SharedElement | P::ReorderGroup |
        P::MediaTitle | P::MediaArtist | P::MediaAlbum | P::MediaArtwork | P::SeekbackwardOffset |
        P::SeekforwardOffset | P::ColorSpace | P::ColorType | P::StatusBarStyle | P::StatusBarAnimation |
        P::IntersectMargin | P::ListRows |
        P::NavigationGrabber | P::Wakelock | P::MidiInputs | P::NavigationInitialDetent |
        P::Start | P::End | P::TextReservation |
        P::Decorations | P::DecorationStyles | P::DefaultSurface | P::Partition | P::AppleAllowsBackForwardNavigationGestures | P::AppleAllowsMagnification | P::AppleInactiveSchedulingPolicy | P::Atoms |
        P::AtomStyles | P::AtomFaces | P::Orientationlock | P::KeepMounted |
        P::ParagraphDirs | P::NavigationHistory | P::ReturnPresses | P::SystemBarsHidden |
        P::SvgRelativeFontWeight | P::GlassInteractive | P::Tip | P::TipMessage |
        P::TipImage | P::TipDone => Behaviour("this property needs host behaviour beyond an HTML attribute"),
    }
}

pub(crate) fn is_presence(id: PropId) -> bool {
    matches!(
        disposition(id),
        Disposition::Attribute(_, Printer::Presence | Printer::InversePresence, _)
    )
}

pub(crate) fn editor_scope(control: bool, editable: bool) -> Result<(), String> {
    if control && editable {
        Err("readonly needs a text input or textarea; use disabled on this control".into())
    } else {
        Ok(())
    }
}
pub(crate) fn native_focus_hint(binding: &exact_plan::BindingsRow) -> bool {
    binding.kind == exact_plan::BindingKind::Prop && binding.id == PropId::FocusGuide as u16
}

pub(crate) fn omitted(id: PropId, value: &str) -> bool {
    match disposition(id) {
        Disposition::Attribute(_, Printer::Presence, _) | Disposition::AtSite(..) => {
            value == "false"
        }
        Disposition::Attribute(_, Printer::InversePresence, _) => value == "true",
        _ => false,
    }
}
pub(crate) fn live(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == PropId::Editable as u16
            && crate::active::reads_state(plan, b.expr)
    })
}

pub(crate) fn accepts(target: Target, tag: &str, namespace: &str) -> bool {
    match target {
        Target::Any => true,
        Target::Input => matches!(tag, "input" | "textarea"),
        Target::FormControl => matches!(tag, "input" | "textarea" | "button" | "select"),
        Target::Disableable => matches!(tag, "input" | "textarea" | "button" | "select" | "option"),
        Target::Field => matches!(tag, "input" | "textarea" | "select"),
        Target::Value => matches!(tag, "input" | "textarea" | "select" | "option" | "progress"),
        Target::Button => matches!(tag, "button" | "input"),
        Target::Dialog => tag == "dialog",
        Target::TableHeader => tag == "th" && namespace == super::nodes::HTML,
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
    if matches!(
        disposition(id),
        Disposition::Elsewhere(_) | Disposition::Inert(_)
    ) {
        return Ok(String::new());
    }
    let (name, printer) = row(id, tag, namespace)?;
    let bad = || format!("property {} needs a {printer:?} value", id.name());
    let text = match printer {
        Printer::Presence | Printer::InversePresence => {
            return match value.as_bool() {
                Some(v) if v == (printer == Printer::Presence) => Ok(format!(" {name}")),
                Some(_) => Ok(String::new()),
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
    if printer == Printer::Image {
        image_url(&text)?;
    }
    let text = if printer == Printer::Image {
        crate::assets::url(&text).into_owned()
    } else if printer == Printer::Tokens {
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
fn expression(
    plan: &crate::plan::Plan,
    code: exact_plan::Code,
    id: PropId,
    value: &str,
    tag: &str,
    namespace: &str,
) -> Result<String, String> {
    if matches!(
        disposition(id),
        Disposition::Elsewhere(_) | Disposition::Inert(_)
    ) {
        return Ok("...{}".into());
    }
    if id == PropId::Href && namespace == super::nodes::HTML && crate::routes::enabled(plan) {
        let value = match serde_json::from_str::<String>(value) {
            Ok(raw) => {
                if raw.contains('#') {
                    plan.facts.fragment_href.set(true);
                }
                crate::resource::quote(&if raw.starts_with('/') && !raw.starts_with("//") {
                    crate::routes::href(plan, &raw)?
                } else {
                    raw
                })
            }
            Err(_) => {
                plan.facts.route_href.set(true);
                if !plan.facts.fragment_href.get() && crate::routes::fragment_link(plan, code) {
                    plan.facts.fragment_href.set(true);
                }
                format!("routeHref({value})")
            }
        };
        return Ok(format!("href:{value}"));
    }
    let (name, printer) = row(id, tag, namespace)?;
    if matches!(printer, Printer::Reference | Printer::References) {
        let text: String = serde_json::from_str(value)
            .map_err(|_| "id references need a constant target; author a stable id")?;
        for target in text.split_ascii_whitespace() {
            target_site(plan, None, target)?;
        }
    }
    let value = if matches!(printer, Printer::Presence | Printer::InversePresence) {
        let (yes, no) = if printer == Printer::Presence {
            ("\"\"", "null")
        } else {
            ("null", "\"\"")
        };
        match value {
            "true" => yes.into(),
            "false" => no.into(),
            _ => format!("({value}?{yes}:{no})"),
        }
    } else if printer == Printer::Tokens {
        match serde_json::from_str::<String>(value) {
            Ok(text) => {
                crate::resource::quote(&text.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
            }
            Err(_) => format!("String({value}).trim().split(/\\s+/).join(' ')"),
        }
    } else if printer == Printer::Image {
        match serde_json::from_str::<String>(value) {
            Ok(source) => {
                image_url(&source)?;
                crate::resource::quote(&crate::assets::url(&source))
            }
            Err(_) => format!("$image({value})"),
        }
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

/// Sources from app data may name browser network URLs or relative paths.
/// Other schemes require a separate publication policy.
fn image_url(source: &str) -> Result<(), String> {
    if source.starts_with("symbol:") {
        return Err(format!("imageSource {source} has no licensed web symbol asset; supply licensed application SVG art or a browser image URL"));
    }
    let head = source.trim().split(['/', '?', '#']).next().unwrap_or("");
    if head.split_once(':').is_some_and(|(scheme, _)| {
        !URL_SCHEMES
            .split('|')
            .any(|s| s.eq_ignore_ascii_case(scheme))
    }) {
        return Err(format!("imageSource scheme in {source:?} is refused; use http, https or a relative browser URL"));
    }
    if source.chars().any(|c| c.is_control()) {
        return Err("imageSource contains control characters; use a browser URL".into());
    }
    Ok(())
}
pub(crate) fn binding(plan: &Plan, site: usize, id: PropId) -> Option<exact_plan::BindingsRow> {
    plan.node(exact_plan::NodesId(site as u32))
        .bindings
        .iter()
        .map(|b| plan.binding(b))
        .find(|b| b.kind == exact_plan::BindingKind::Prop && b.id == id as u16)
}
pub(crate) fn literal(plan: &Plan, site: usize, id: PropId) -> Option<String> {
    binding(plan, site, id)
        .and_then(|b| lower(plan, b.expr, &Scope::default()).ok())
        .and_then(|v| serde_json::from_str(&v).ok())
}

pub(crate) fn has_prop(plan: &Plan, site: usize, id: PropId) -> bool {
    binding(plan, site, id).is_some()
}
fn parent_arms(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> Vec<exact_plan::ArmsId> {
    fn collect(
        plan: &crate::plan::Plan,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
        out: &mut Vec<exact_plan::ArmsId>,
    ) {
        if let Some(p) = parent {
            let n = plan.node(p);
            collect(plan, n.parent, n.arm, out);
        } else if let Some(a) = arm {
            let r = &plan.regions[plan.arms[a.0 as usize].region.0 as usize];
            collect(plan, r.parent, r.arm, out);
            out.push(a);
        }
    }
    let mut out = vec![];
    collect(plan, parent, arm, &mut out);
    out
}
fn arms(plan: &Plan, site: usize) -> Vec<exact_plan::ArmsId> {
    let n = plan.node(exact_plan::NodesId(site as u32));
    parent_arms(plan, n.parent, n.arm)
}
pub(crate) fn site_scope(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> Scope {
    parent_arms(plan, parent, arm)
        .last()
        .map(|a| Scope::at_arm(plan, *a))
        .unwrap_or_default()
}
fn repeated_site(plan: &crate::plan::Plan, site: usize) -> bool {
    let n = plan.node(exact_plan::NodesId(site as u32));
    crate::admission::repeated(plan, n.parent, n.arm)
}
fn instance_id(plan: &crate::plan::Plan, site: usize, name: &str) -> String {
    let depth = arms(plan, site)
        .iter()
        .filter(|a| {
            plan.regions[plan.arms[a.0 as usize].region.0 as usize].kind
                == exact_plan::RegionKind::Each
        })
        .count();
    format!(
        "{}+encodeURIComponent(JSON.stringify($ids.slice(0,{depth})))",
        crate::resource::quote(&format!("{name}@{site}:"))
    )
}
fn route_owner(plan: &crate::plan::Plan, site: usize) -> Option<usize> {
    let n = plan.node(exact_plan::NodesId(site as u32));
    if literal(plan, site, PropId::NavigationKey).is_some() {
        return Some(site);
    }
    let mut parent = n.parent;
    let mut arm = n.arm;
    while parent.is_none() {
        let a = arm?;
        let r = &plan.regions[plan.arms[a.0 as usize].region.0 as usize];
        parent = r.parent;
        arm = r.arm;
    }
    route_owner(plan, parent?.0 as usize)
}
fn id_binding(plan: &crate::plan::Plan, site: usize) -> Option<exact_plan::BindingsRow> {
    plan.node(exact_plan::NodesId(site as u32))
        .bindings
        .iter()
        .map(|b| plan.binding(b))
        .find(|b| b.kind == exact_plan::BindingKind::Prop && b.id == PropId::Id as u16)
}
fn id_scope(plan: &crate::plan::Plan, site: usize) -> crate::expr::Scope {
    let n = plan.node(exact_plan::NodesId(site as u32));
    site_scope(plan, n.parent, n.arm)
}
// An injective template of the list key names one possible row. Other data
// expressions cannot prove a unique target and retain the named refusal.
fn keyed_template(plan: &crate::plan::Plan, site: usize) -> Option<(String, String)> {
    let binding = id_binding(plan, site)?;
    let context = arms(plan, site);
    let region = plan.region(plan.arm(*context.last()?).region);
    if region.kind != exact_plan::RegionKind::Each {
        return None;
    }
    let scope = id_scope(plan, site);
    let value = crate::expr::lower(plan, binding.expr, &scope).ok()?;
    let key = crate::expr::lower(plan, region.key, &scope).ok()?;
    let literals: Vec<_> = exact_runner::vm::instructions(plan.code(binding.expr))
        .filter_map(|i| i.ok())
        .filter(|i| i.op == exact_plan::Opcode::Str)
        .map(|i| plan.str(exact_plan::StrId(i.args[0] as u32)).to_string())
        .chain(std::iter::once(String::new()))
        .collect();
    for key_value in [&key, &format!("String({key})")] {
        for prefix in &literals {
            for suffix in &literals {
                let mut expected = key_value.to_string();
                if !prefix.is_empty() {
                    expected = format!("({}+{expected})", crate::resource::quote(prefix));
                }
                if !suffix.is_empty() {
                    expected = format!("({expected}+{})", crate::resource::quote(suffix));
                }
                if value == expected {
                    return Some((prefix.clone(), suffix.clone()));
                }
            }
        }
    }
    None
}
fn possible_id(plan: &crate::plan::Plan, site: usize, name: &str) -> bool {
    if literal(plan, site, PropId::Id).as_deref() == Some(name) {
        return true;
    }
    if let Some((prefix, suffix)) = keyed_template(plan, site) {
        return name
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(&suffix))
            .is_some();
    }
    let Some(binding) = id_binding(plan, site) else {
        return false;
    };
    let mut found = false;
    crate::expr::finite(plan, binding.expr, &id_scope(plan, site), &mut |v| {
        found |= v.text() == name;
        Ok(crate::resource::quote(v.text()))
    })
    .is_ok()
        && found
}
pub(crate) fn target_site(
    plan: &crate::plan::Plan,
    from: Option<usize>,
    name: &str,
) -> Result<usize, String> {
    let candidates: Vec<_> = (0..plan.nodes.len())
        .filter(|&i| possible_id(plan, i, name))
        .collect();
    let context = from.map(|i| arms(plan, i)).unwrap_or_default();
    let visible: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|&i| {
            let target = arms(plan, i);
            (target.is_empty()
                || keyed_template(plan, i).is_some()
                || (from.is_some() && context.starts_with(&target)))
                && from.is_none_or(|source| {
                    route_owner(plan, i).is_none()
                        || route_owner(plan, i) == route_owner(plan, source)
                })
        })
        .collect();
    if visible.len() != 1 {
        return Err(format!("id reference {name:?} from site {from:?} matches target sites {candidates:?}; give exactly one target in the same row or one unconditional target"));
    }
    Ok(visible[0])
}
/// Per-site attributes share the same declaration and value printer. References
/// select a lifetime before emission; a repeated target follows its row's key.
#[allow(clippy::too_many_arguments, reason = "Grouping adds a one-use type.")]
pub(crate) fn expression_scoped(
    plan: &crate::plan::Plan,
    site: usize,
    id: PropId,
    code: exact_plan::Code,
    value: &str,
    tag: &str,
    ns: &str,
    scope: &crate::expr::Scope,
    retained: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    if let Disposition::AtSite(name, printer) = disposition(id) {
        return printer
            .present(plan, site, value.parse().ok())?
            .map(|text| Ok(format!("'{name}':{}", crate::resource::quote(&text))))
            .unwrap_or_else(|| Err(format!("property {} has no site value", id.name())));
    }
    if id == PropId::Type
        && plan.router.is_some()
        && plan.node(exact_plan::NodesId(site as u32)).node_type
            == exact_kernel::NodeType::TextInput as u8
        && literal(plan, site, id).is_none()
    {
        let typ = binding(plan, site, id).ok_or("a changing input type needs a binding")?;
        crate::expr::finite(plan, typ.expr, scope, &mut |value| match value.as_str() {
            Some("text" | "password") => Ok(String::new()),
            _ => Err("a changing input type needs text or password in every arm".into()),
        })?;
    }
    if id == PropId::ImageSource {
        if let Ok(source) = serde_json::from_str::<String>(value) {
            if source.starts_with("symbol:") {
                let (view_box, paths) = symbol(&source)?;
                let role = if has_prop(plan, site, PropId::AccessibilityRole) {
                    ""
                } else {
                    ",role:'img'"
                };
                let symbol = crate::grouped::symbol_mark(plan, site, &source)
                    .map(|(name, value)| format!(",'{name}':'{value}'"))
                    .unwrap_or_default();
                return Ok(format!(
                    "viewBox:{},width:'1em',height:'1em'{role},'data-symbol':{}{symbol}",
                    crate::resource::quote(&view_box),
                    crate::resource::quote(&paths)
                ));
            }
        }
    }
    let printer = match disposition(id) {
        Disposition::Attribute(_, p, _) => Some(p),
        _ => None,
    };
    if matches!(printer, Some(Printer::Reference | Printer::References)) {
        let (name, _) = row(id, tag, ns)?;
        let resolve = |text: &str| -> Result<String, String> {
            if printer == Some(Printer::Reference) && text.split_ascii_whitespace().count() > 1 {
                return Err(format!("property {} needs one id", id.name()));
            }
            let values = text
                .split_ascii_whitespace()
                .map(|name| {
                    let target = target_site(plan, Some(site), name)?;
                    Ok(
                        if repeated_site(plan, target)
                            && literal(plan, target, PropId::Id).is_some()
                        {
                            instance_id(plan, target, name)
                        } else {
                            crate::resource::quote(name)
                        },
                    )
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(if values.is_empty() {
                "\"\"".into()
            } else {
                values.join("+' '+")
            })
        };
        let lowered = if let Ok(text) = serde_json::from_str::<String>(value) {
            resolve(&text)?
        } else {
            let binding = plan
                .node(exact_plan::NodesId(site as u32))
                .bindings
                .iter()
                .map(|b| plan.binding(b))
                .find(|b| b.kind == exact_plan::BindingKind::Prop && b.id == id as u16)
                .ok_or("reference binding is absent")?;
            let reference = crate::expr::lower(plan, binding.expr, scope)?;
            match crate::expr::finite(plan, binding.expr, scope, &mut |v| resolve(v.text())) {
                Ok((value, _)) => value,
                Err(_) => {
                    let matches = (0..plan.nodes.len())
                        .filter(|&target| {
                            keyed_template(plan, target).is_some()
                                && arms(plan, target) == arms(plan, site)
                                && id_binding(plan, target).is_some_and(|b| {
                                    crate::expr::lower(plan, b.expr, scope).as_deref()
                                        == Ok(reference.as_str())
                                })
                        })
                        .count();
                    if matches != 1 {
                        return Err("id references need finite targets or one matching keyed-row id; replace the unbounded target with literal alternatives".into());
                    }
                    retained()?
                }
            }
        };
        let name = if name.contains('-') {
            format!("'{name}'")
        } else {
            name.into()
        };
        return Ok(format!("{name}:{lowered}"));
    }
    if id == PropId::Id && repeated_site(plan, site) {
        if let Some(name) = literal(plan, site, id) {
            return Ok(format!("id:{}", instance_id(plan, site, &name)));
        }
    }
    if id == PropId::AlertPart {
        let part: String =
            serde_json::from_str(value).map_err(|_| "alertPart needs a compiler literal")?;
        if part == "actions" {
            return Ok("...{}".into());
        }
        let name =
            literal(plan, site, PropId::Id).unwrap_or_else(|| format!("_exact_alert_{site}"));
        return Ok(if repeated_site(plan, site) {
            format!("id:{}", instance_id(plan, site, &name))
        } else {
            format!("id:{}", crate::resource::quote(&name))
        });
    }
    if id == PropId::AccessibilityLabel
        && literal(plan, site, PropId::AlertPart).as_deref() == Some("message")
    {
        return Ok("...{}".into());
    }
    let value = if matches!(
        disposition(id),
        Disposition::Elsewhere(_) | Disposition::Inert(_)
    ) {
        value.to_owned()
    } else {
        retained()?
    };
    let value = value.as_str();
    let mut out = expression(plan, code, id, value, tag, ns)?;
    if id == PropId::AccessibilityRole && value == "\"alertdialog\"" {
        for (attr, target) in alert_targets(plan, site)? {
            let name = literal(plan, target, PropId::Id)
                .unwrap_or_else(|| format!("_exact_alert_{target}"));
            out.push_str(&format!(
                ",'{attr}':{}",
                if repeated_site(plan, target) {
                    instance_id(plan, target, &name)
                } else {
                    crate::resource::quote(&name)
                }
            ));
        }
    }
    if id == PropId::ImageSource {
        let loading = if has_prop(plan, site, PropId::Loading) {
            ""
        } else {
            "loading:'lazy',"
        };
        out = format!("{loading}decoding:'async',{out}");
    }
    if id == PropId::AccessibilityLabel && tag == "img" {
        out = out.replacen("'aria-label':", "alt:", 1);
    }
    if id == PropId::AccessibilityLabel
        && tag == "svg"
        && plan.node(exact_plan::NodesId(site as u32)).node_type
            == exact_kernel::NodeType::Image as u8
        && !has_prop(plan, site, PropId::AccessibilityRole)
        && !has_prop(plan, site, PropId::AccessibilityElementsHidden)
    {
        match serde_json::from_str::<String>(value) {
            Ok(label) if !label.is_empty() => {}
            Ok(_) => out.push_str(",'aria-hidden':true"),
            Err(_) => out.push_str(&format!(",'aria-hidden':({value}==='')")),
        }
    }
    Ok(out)
}
fn alert_targets(
    plan: &crate::plan::Plan,
    site: usize,
) -> Result<Vec<(&'static str, usize)>, String> {
    let mut out = vec![];
    for (part, attr) in [
        ("title", "aria-labelledby"),
        ("message", "aria-describedby"),
    ] {
        let candidates: Vec<_> = (0..plan.nodes.len())
            .filter(|&i| {
                plan.node(exact_plan::NodesId(i as u32)).parent
                    == Some(exact_plan::NodesId(site as u32))
                    && literal(plan, i, PropId::AlertPart).as_deref() == Some(part)
            })
            .collect();
        if candidates.len() > 1 {
            return Err(format!(
                "alert {site} has duplicate {part} sites {candidates:?}; keep one marked part"
            ));
        }
        if let Some(&target) = candidates.first() {
            out.push((attr, target));
        }
    }
    Ok(out)
}
pub(crate) fn viewport_meta(plan: &Plan, fragment: bool) -> Result<String, (usize, String)> {
    let root = plan.nodes.iter().position(|node| node.parent.is_none());
    let mut content = String::new();
    for (prop, name, choices) in [
        (
            PropId::ViewportFit,
            "viewport-fit",
            ["auto", "contain", "cover"],
        ),
        (
            PropId::InteractiveWidget,
            "interactive-widget",
            ["resizes-content", "resizes-visual", "overlays-content"],
        ),
    ] {
        if fragment && prop == PropId::ViewportFit {
            continue;
        }
        let mut selected = None;
        for (site, node) in plan.nodes.iter().enumerate() {
            for binding in node
                .bindings
                .iter()
                .map(|id| plan.binding(id))
                .filter(|binding| {
                    binding.kind == exact_plan::BindingKind::Prop && binding.id == prop as u16
                })
            {
                if prop == PropId::InteractiveWidget && (fragment || root != Some(site)) {
                    return Err((
                        site,
                        format!("{name} belongs on the first root of a standalone document"),
                    ));
                }
                let value: String = lower(plan, binding.expr, &Scope::default())
                    .ok()
                    .and_then(|value| serde_json::from_str(&value).ok())
                    .ok_or_else(|| (site, format!("{name} needs constant document metadata")))?;
                if !choices.contains(&value.as_str())
                    || selected.as_ref().is_some_and(|old| old != &value)
                {
                    return Err((
                        site,
                        format!(
                            "{name} conflicts or has an invalid value {value:?}; choose one of {}",
                            choices.join(", ")
                        ),
                    ));
                }
                selected = Some(value);
            }
        }
        if let Some(value) = selected {
            content.push_str(&format!(",{name}={value}"));
        }
    }
    Ok(content)
}

pub(crate) fn attribute_at(
    plan: &Plan,
    runner: &exact_runner::Runner<()>,
    node: exact_kernel::NodeRef<'_>,
    id: PropId,
    value: &PropValue,
    (tag, ns): (&str, &str),
    ids: &[String],
) -> Result<String, String> {
    if id == PropId::Value && tag == "select" {
        return Ok(String::new());
    }
    let (site, path) = runner.site_of(node.id).ok_or("property has no plan site")?;
    let site = site.0 as usize;
    if let Disposition::AtSite(name, printer) = disposition(id) {
        return Ok(printer
            .present(plan, site, value.as_bool())?
            .map(|text| format!(" {name}=\"{}\"", super::escape(&text)))
            .unwrap_or_default());
    }
    if id == PropId::ImageSource
        && node.style.mask.has(exact_kernel::StyleId::TintColor)
        && !value.as_str().is_some_and(|s| s.starts_with("symbol:"))
    {
        return Err(RASTER_TINT.into());
    }
    if id == PropId::ImageSource && value.as_str().is_some_and(|s| s.starts_with("symbol:")) {
        let (view_box, _) = symbol(value.as_str().unwrap())?;
        let hidden = has_prop(plan, site, PropId::AccessibilityLabel)
            && node
                .props
                .str(PropId::AccessibilityLabel)
                .is_none_or(str::is_empty)
            && !has_prop(plan, site, PropId::AccessibilityRole)
            && !has_prop(plan, site, PropId::AccessibilityElementsHidden);
        let symbol = crate::grouped::symbol_mark(plan, site, value.as_str().unwrap())
            .map(|(name, value)| format!(" {name}=\"{value}\""))
            .unwrap_or_default();
        return Ok(format!(
            " viewBox=\"{}\" width=\"1em\" height=\"1em\"{}{}{symbol}",
            super::escape(&view_box),
            if has_prop(plan, site, PropId::AccessibilityRole) {
                ""
            } else {
                " role=\"img\""
            },
            if hidden { " aria-hidden=\"true\"" } else { "" }
        ));
    }
    let target_id = |target: usize, name: &str| -> Result<String, String> {
        if !repeated_site(plan, target) || literal(plan, target, PropId::Id).is_none() {
            return Ok(name.into());
        }
        fn find(
            runner: &exact_runner::Runner<()>,
            node: exact_kernel::NodeRef<'_>,
            target: usize,
            path: &[exact_runner::instance::InstanceStep],
            found: &mut Vec<exact_kernel::ViewId>,
        ) {
            if runner
                .site_of(node.id)
                .is_some_and(|(s, p)| s.0 as usize == target && path.starts_with(&p))
            {
                found.push(node.id);
            }
            for child in node.child_nodes() {
                find(runner, child, target, path, found);
            }
        }
        let mut found = vec![];
        for root in runner.kernel().roots() {
            find(
                runner,
                runner.kernel().node(root).unwrap(),
                target,
                &path,
                &mut found,
            );
        }
        if found.len() != 1 {
            return Err(format!("id reference {name:?} from site {site} matches {} instances of target site {target}; keep exactly one in this row",found.len()));
        }
        Ok(format!("{name}@{:?}", found[0]))
    };
    if let Disposition::Attribute(_, printer @ (Printer::Reference | Printer::References), _) =
        disposition(id)
    {
        let (name, _) = row(id, tag, ns)?;
        let text = value.as_str().ok_or("id references need text")?;
        if printer == Printer::Reference && text.split_ascii_whitespace().count() > 1 {
            return Err(format!("property {} needs one id", id.name()));
        }
        let resolved = text
            .split_ascii_whitespace()
            .map(|name| target_id(target_site(plan, Some(site), name)?, name))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(format!(
            " {name}=\"{}\"",
            super::escape(&resolved.join(" "))
        ));
    }
    if id == PropId::Id && repeated_site(plan, site) && literal(plan, site, id).is_some() {
        return Ok(format!(
            " id=\"{}\"",
            super::escape(&format!(
                "{}@{:?}",
                value.as_str().ok_or("id needs text")?,
                node.id
            ))
        ));
    }
    if id == PropId::AlertPart {
        if value.as_str() == Some("actions") || node.props.str(PropId::Id).is_some() {
            return Ok(String::new());
        }
        return Ok(format!(
            " id=\"{}\"",
            target_id(site, &format!("_exact_alert_{site}"))?
        ));
    }
    if id == PropId::AccessibilityLabel
        && literal(plan, site, PropId::AlertPart).as_deref() == Some("message")
    {
        return Ok(String::new());
    }
    let mut out = attribute(id, value, tag, ns, ids)?;
    if id == PropId::AccessibilityRole && value.as_str() == Some("alertdialog") {
        for (attr, target) in alert_targets(plan, site)? {
            let name = literal(plan, target, PropId::Id)
                .unwrap_or_else(|| format!("_exact_alert_{target}"));
            out.push_str(&format!(
                " {attr}=\"{}\"",
                super::escape(&target_id(target, &name)?)
            ));
        }
    }
    if id == PropId::ImageSource {
        if !has_prop(plan, site, PropId::Loading) {
            out.push_str(" loading=\"lazy\"");
        }
        out.push_str(" decoding=\"async\"");
    }
    if id == PropId::AccessibilityLabel && tag == "img" {
        out = out.replacen(" aria-label=", " alt=", 1);
    }
    Ok(out)
}

const URL_SCHEMES: &str = "http|https";
pub(crate) fn image_runtime() -> String {
    format!(
        r#"function $image(s){{if(typeof s!=='string'||/\p{{Cc}}/u.test(s)||(/^[^/?#]*:/.test(s.trim())&&!/^(?:{URL_SCHEMES}):/i.test(s.trim())))throw Error('imageSource needs http, https or a relative browser URL; symbols need licensed web art');return s;}}"#
    )
}

/// Portable web artwork is declared in the schema under the repository's MIT licence.
/// Opaque platform names with no web row remain a named build refusal.
pub(crate) fn symbol(source: &str) -> Result<(String, String), String> {
    let name = source
        .strip_prefix("symbol:")
        .ok_or("symbol source needs its namespace")?;
    let art=exact_kernel::symbol_path(name).ok_or_else(||format!("imageSource {source} has no licensed portable web glyph; supply application SVG art or a browser image URL"))?;
    let paint = if art.filled {
        format!(
            "fill=\"currentColor\" fill-rule=\"{}\"",
            if art.even_odd { "evenodd" } else { "nonzero" }
        )
    } else {
        "fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"".into()
    };
    Ok((
        art.view_box.into(),
        art.d
            .split(';')
            .map(|d| format!("<path d=\"{}\" {paint}></path>", super::escape(d)))
            .collect(),
    ))
}

pub(crate) const RASTER_TINT: &str = "style tint_color on browser images needs a template image mask; use a symbol or inline SVG with currentColor";

#[cfg(test)]
#[path = "image_hint_tests.rs"]
mod image_hint_tests;

pub(crate) fn stepped_range(plan: &Plan, site: usize) -> bool {
    literal(plan, site, PropId::Type).as_deref() == Some("range")
}
pub(crate) fn range_min(plan: &Plan, site: usize, scope: &Scope) -> Result<String, String> {
    let Some(binding) = binding(plan, site, PropId::Min) else {
        return Ok("0".into());
    };
    let value = lower(plan, binding.expr, scope)?;
    if let Ok(text) = serde_json::from_str::<String>(&value) {
        let mut props = exact_kernel::PropList::new();
        props.set(PropId::Min, text.into());
        return Ok(exact_kernel::Range::of(&props).min.to_string());
    }
    crate::expr::Helper::Number.require(plan);
    Ok(format!("($num(String({value}))??0)"))
}
