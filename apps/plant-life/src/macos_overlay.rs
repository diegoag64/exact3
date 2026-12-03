//! Native macOS AppKit presenter for Exact Contract UI mounted directly over
//! the Direct Metal `CAMetalLayer` game window (LLP 1187.000 A3, LLP 1115).
//!
//! Uses only Apple public AppKit, QuartzCore, Foundation, and CoreGraphics APIs.

use crate::session::{ContractSession, PaintKind, PaintNode};
use exact_game_core::data;
use exact_game_native::Overlay;
use exact_game_plant_life::contract_hud::SAY;
use exact_kernel::{AxisOffer, TextMeasureRequest, TextMeasurer, TextMetrics, ViewId};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DeclaredClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibilityRole, NSColor, NSCursor, NSEvent, NSFont, NSFontAttributeName,
    NSFontWeightBlack, NSFontWeightBold, NSFontWeightHeavy, NSFontWeightLight, NSFontWeightMedium,
    NSFontWeightRegular, NSFontWeightSemibold, NSFontWeightThin, NSFontWeightUltraLight,
    NSLineBreakMode, NSStringDrawingOptions, NSTextField, NSView,
};
use objc2_core_foundation::{CFRetained, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGColor;
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::CATransaction;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use winit::window::Window;

type PostFn = Box<dyn Fn(String, Vec<u8>) + Send + Sync>;

fn font_weight_ns(weight: u16) -> CGFloat {
    // SAFETY: Public AppKit extern constants.
    unsafe {
        match weight {
            0..=149 => NSFontWeightUltraLight,
            150..=249 => NSFontWeightThin,
            250..=349 => NSFontWeightLight,
            350..=449 => NSFontWeightRegular,
            450..=549 => NSFontWeightMedium,
            550..=649 => NSFontWeightSemibold,
            650..=749 => NSFontWeightBold,
            750..=849 => NSFontWeightHeavy,
            _ => NSFontWeightBlack,
        }
    }
}

fn make_ns_font(size: f32, weight: u16, tabular: bool) -> Retained<NSFont> {
    let w = font_weight_ns(weight);
    let sz = CGFloat::from(size.max(8.0));
    if tabular {
        NSFont::monospacedDigitSystemFontOfSize_weight(sz, w)
    } else {
        NSFont::systemFontOfSize_weight(sz, w)
    }
}

fn cg_color(rgba: [f32; 4]) -> CFRetained<CGColor> {
    CGColor::new_srgb(
        CGFloat::from(rgba[0]),
        CGFloat::from(rgba[1]),
        CGFloat::from(rgba[2]),
        CGFloat::from(rgba[3]),
    )
}

fn ns_color(rgba: [f32; 4]) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        CGFloat::from(rgba[0]),
        CGFloat::from(rgba[1]),
        CGFloat::from(rgba[2]),
        CGFloat::from(rgba[3]),
    )
}

/// Real AppKit SF Pro text measurer plugged into `exact_kernel::Kernel`.
pub struct AppKitTextMeasurer;

impl TextMeasurer for AppKitTextMeasurer {
    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        let mut combined = String::new();
        for run in request.runs {
            combined.push_str(&run.text);
        }
        let style = request.runs[0].style;
        let font = make_ns_font(
            style.font_size,
            style.font_weight,
            style.font_variant_numeric != 0,
        );
        let line_h = (font.ascender() - font.descender() + font.leading()).ceil() as f32;
        if combined.is_empty() {
            return TextMetrics {
                width: 0.0,
                height: line_h.max(style.font_size),
                first_baseline: Some(font.ascender() as f32),
                pending: false,
            };
        }
        let max_w = match request.width {
            AxisOffer::Definite(w) if w.is_finite() && w > 0.0 => CGFloat::from(w),
            _ => 10_000.0,
        };
        let ns_str = NSString::from_str(&combined);
        let font_obj: &AnyObject = &font;
        // SAFETY: NSFontAttributeName is a public AppKit key and NSFont is its value type.
        let attrs = unsafe { NSDictionary::from_slices(&[NSFontAttributeName], &[font_obj]) };
        let attr_str = unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &ns_str,
                Some(&attrs),
            )
        };
        let bounds = unsafe {
            let rect: CGRect = msg_send![
                &attr_str,
                boundingRectWithSize: CGSize::new(max_w, 10_000.0),
                options: NSStringDrawingOptions::UsesLineFragmentOrigin.union(NSStringDrawingOptions::UsesFontLeading),
                context: std::ptr::null::<AnyObject>()
            ];
            rect
        };
        TextMetrics {
            // Return true visual glyph width (+1.5 pt subpixel safety); `sync_views` expands
            // NSTextField frames by (-2 pt, +4.5 pt) to cancel NSTextFieldCell's 2 pt side insets.
            width: (bounds.size.width.ceil() as f32 + 1.5).min(max_w as f32),
            height: (bounds.size.height.ceil() as f32 + 1.0).max(line_h + 1.0),
            first_baseline: Some(font.ascender() as f32),
            pending: false,
        }
    }
}

struct RootIvars {
    // Hit targets sorted back-to-front: (view_id, frame, is_button, view)
    interactive: RefCell<Vec<(CGRect, bool, Retained<NSView>)>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RootIvars]
    struct ExactHudRootView;

    impl ExactHudRootView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            false
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            // Convert from superview coordinates to this root view's flipped coordinates.
            let superview = unsafe { self.superview() };
            let local = self.convertPoint_fromView(point, superview.as_deref());
            let items = self.ivars().interactive.borrow();
            // Walk topmost first: buttons take priority over panels; open space returns nil
            // so mouse clicks & drags pass straight through to the Direct Metal 3D game.
            for (rect, _, view) in items.iter().rev() {
                let inside = local.x >= rect.origin.x
                    && local.x <= rect.origin.x + rect.size.width
                    && local.y >= rect.origin.y
                    && local.y <= rect.origin.y + rect.size.height;
                if inside {
                    return Retained::as_ptr(view) as *mut NSView;
                }
            }
            std::ptr::null_mut()
        }
    }
);

impl ExactHudRootView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(RootIvars {
            interactive: RefCell::new(Vec::new()),
        });
        // SAFETY: Designated initializer of NSView on main thread.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setZPosition(100.0);
        }
        view
    }
}

struct BoxIvars;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = BoxIvars]
    struct ExactHudBoxView;

    impl ExactHudBoxView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            false
        }
    }
);

impl ExactHudBoxView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(BoxIvars);
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setWantsLayer(true);
        view
    }
}

struct SharedState {
    session: ContractSession,
    post: Option<PostFn>,
    root: Option<Retained<ExactHudRootView>>,
    views: HashMap<ViewId, Retained<NSView>>,
    kinds: HashMap<ViewId, PaintKind>,
}

struct ButtonIvars {
    node_id: Cell<ViewId>,
    state: Rc<RefCell<SharedState>>,
    base_opacity: Cell<f32>,
    pressed: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ButtonIvars]
    struct ExactHudButtonView;

    impl ExactHudButtonView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            false
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        #[unsafe(method(accessibilityRole))]
        fn accessibility_role(&self) -> *const NSAccessibilityRole {
            // SAFETY: Public NSAccessibilityButtonRole constant.
            unsafe { objc2_app_kit::NSAccessibilityButtonRole as *const NSAccessibilityRole }
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let bounds = self.bounds();
            let cursor = NSCursor::pointingHandCursor();
            self.addCursorRect_cursor(bounds, &cursor);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            self.ivars().pressed.set(true);
            if let Some(layer) = self.layer() {
                layer.setOpacity((self.ivars().base_opacity.get() * 0.72).clamp(0.1, 1.0));
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let was_pressed = self.ivars().pressed.replace(false);
            if let Some(layer) = self.layer() {
                layer.setOpacity(self.ivars().base_opacity.get());
            }
            if !was_pressed {
                return;
            }
            let loc = self.convertPoint_fromView(event.locationInWindow(), None);
            let b = self.bounds();
            let inside = loc.x >= b.origin.x
                && loc.x <= b.origin.x + b.size.width
                && loc.y >= b.origin.y
                && loc.y <= b.origin.y + b.size.height;
            if inside {
                let id = self.ivars().node_id.get();
                let shared = self.ivars().state.clone();
                handle_button_press(&shared, id);
            }
        }
    }
);

impl ExactHudButtonView {
    fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        id: ViewId,
        state: Rc<RefCell<SharedState>>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ButtonIvars {
            node_id: Cell::new(id),
            state,
            base_opacity: Cell::new(1.0),
            pressed: Cell::new(false),
        });
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setWantsLayer(true);
        view
    }
}

fn handle_button_press(shared: &Rc<RefCell<SharedState>>, id: ViewId) {
    let posts = {
        let mut st = shared.borrow_mut();
        match st.session.press(id) {
            Ok(posts) => posts,
            Err(err) => {
                eprintln!("contract press error: {err}");
                return;
            }
        }
    };
    {
        let st = shared.borrow();
        if let Some(post) = st.post.as_ref() {
            for cmd in posts {
                post(SAY.to_string(), data::encode(&cmd));
            }
        }
    }
    sync_views(shared);
}

fn apply_layer_style(view: &NSView, node: &PaintNode) {
    view.setWantsLayer(true);
    let Some(layer) = view.layer() else {
        return;
    };
    if let Some(bg) = node.bg {
        let c = cg_color(bg);
        layer.setBackgroundColor(Some(&c));
    } else {
        layer.setBackgroundColor(None);
    }
    if let Some(bc) = node.border_color {
        let c = cg_color(bc);
        layer.setBorderColor(Some(&c));
        layer.setBorderWidth(CGFloat::from(node.border_width));
    } else {
        layer.setBorderColor(None);
        layer.setBorderWidth(0.0);
    }
    layer.setCornerRadius(CGFloat::from(node.radius));
    layer.setMasksToBounds(node.radius > 0.0);
    layer.setOpacity(node.opacity);
}

fn make_text_view(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSTextField> {
    let empty = NSString::from_str("");
    let label = NSTextField::labelWithString(&empty, mtm);
    label.setFrame(frame);
    label.setDrawsBackground(false);
    label.setBezeled(false);
    label.setEditable(false);
    label.setSelectable(false);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label
}

fn sync_views(shared: &Rc<RefCell<SharedState>>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let nodes = {
        let mut st = shared.borrow_mut();
        match st.session.layout() {
            Ok(nodes) => nodes,
            Err(err) => {
                eprintln!("contract layout error: {err}");
                return;
            }
        }
    };

    CATransaction::begin();
    CATransaction::setDisableActions(true);

    let mut st = shared.borrow_mut();
    let Some(root) = st.root.clone() else {
        CATransaction::commit();
        return;
    };

    let mut alive = HashSet::with_capacity(nodes.len());
    let mut ordered_views: Vec<Retained<NSView>> = Vec::with_capacity(nodes.len());
    let mut interactive: Vec<(CGRect, bool, Retained<NSView>)> = Vec::new();

    for node in &nodes {
        // Skip the Canvas root itself (the Direct Metal CAMetalLayer is behind root).
        if node.kind == PaintKind::Canvas {
            continue;
        }
        // Skip invisible non-interactive layout-only boxes to keep the AppKit view tree ultra-lean.
        if node.kind == PaintKind::Box
            && node.bg.is_none()
            && node.border_color.is_none()
            && node.pointer_events_none
        {
            continue;
        }

        alive.insert(node.id);
        let rect = if node.kind == PaintKind::Text {
            // Compensate for NSTextFieldCell's 2 pt left/right internal text inset so
            // glyph ink is optically centered in buttons and never triggers ellipsis truncation.
            NSRect::new(
                NSPoint::new(
                    CGFloat::from(node.frame[0] - 2.0),
                    CGFloat::from(node.frame[1]),
                ),
                NSSize::new(
                    CGFloat::from((node.frame[2] + 4.5).max(0.0)),
                    CGFloat::from((node.frame[3] + 1.0).max(0.0)),
                ),
            )
        } else {
            NSRect::new(
                NSPoint::new(CGFloat::from(node.frame[0]), CGFloat::from(node.frame[1])),
                NSSize::new(
                    CGFloat::from(node.frame[2].max(0.0)),
                    CGFloat::from(node.frame[3].max(0.0)),
                ),
            )
        };

        let kind_changed = st.kinds.get(&node.id) != Some(&node.kind);
        if kind_changed {
            if let Some(old) = st.views.remove(&node.id) {
                old.removeFromSuperview();
            }
        }

        let view: Retained<NSView> = match st.views.get(&node.id).cloned() {
            Some(existing) => existing,
            None => {
                let created: Retained<NSView> = match node.kind {
                    PaintKind::Button => {
                        let btn = ExactHudButtonView::new(mtm, rect, node.id, shared.clone());
                        btn.into_super()
                    }
                    PaintKind::Text => {
                        let lbl = make_text_view(mtm, rect);
                        lbl.into_super().into_super()
                    }
                    PaintKind::Box | PaintKind::Canvas => {
                        let bx = ExactHudBoxView::new(mtm, rect);
                        bx.into_super()
                    }
                };
                root.addSubview(&created);
                st.views.insert(node.id, created.clone());
                st.kinds.insert(node.id, node.kind);
                created
            }
        };

        view.setFrame(rect);
        match node.kind {
            PaintKind::Text => {
                if let Ok(lbl) = view.clone().downcast::<NSTextField>() {
                    let s = NSString::from_str(node.text.as_deref().unwrap_or(""));
                    lbl.setStringValue(&s);
                    let font = make_ns_font(node.font_size, node.font_weight, node.tabular_nums);
                    lbl.setFont(Some(&font));
                    let color = ns_color(node.text_color);
                    lbl.setTextColor(Some(&color));
                    lbl.setAlphaValue(CGFloat::from(node.opacity));
                }
            }
            PaintKind::Button => {
                apply_layer_style(&view, node);
                if let Ok(btn) = view.clone().downcast::<ExactHudButtonView>() {
                    btn.ivars().base_opacity.set(node.opacity);
                }
                interactive.push((
                    CGRect::new(
                        CGPoint::new(CGFloat::from(node.frame[0]), CGFloat::from(node.frame[1])),
                        CGSize::new(CGFloat::from(node.frame[2]), CGFloat::from(node.frame[3])),
                    ),
                    true,
                    view.clone(),
                ));
            }
            PaintKind::Box => {
                apply_layer_style(&view, node);
                if !node.pointer_events_none && (node.bg.is_some() || node.border_color.is_some()) {
                    interactive.push((
                        CGRect::new(
                            CGPoint::new(
                                CGFloat::from(node.frame[0]),
                                CGFloat::from(node.frame[1]),
                            ),
                            CGSize::new(CGFloat::from(node.frame[2]), CGFloat::from(node.frame[3])),
                        ),
                        false,
                        view.clone(),
                    ));
                }
            }
            PaintKind::Canvas => {}
        }

        ordered_views.push(view);
    }

    // Remove retired views.
    let stale: Vec<ViewId> = st
        .views
        .keys()
        .copied()
        .filter(|id| !alive.contains(id))
        .collect();
    for id in stale {
        if let Some(v) = st.views.remove(&id) {
            v.removeFromSuperview();
        }
        st.kinds.remove(&id);
    }

    // Ensure z-order matches paint order (bottom to top).
    for v in &ordered_views {
        root.addSubview(v);
    }
    *root.ivars().interactive.borrow_mut() = interactive;

    CATransaction::commit();
}

/// Renders the real AppKit Contract HUD (`default` + `shop` drawer open) to PNGs
/// in `out_dir` and prints every text node's layout vs `NSTextField::fittingSize`.
pub fn render_hud_audit_pngs(
    contract_source: &str,
    out_dir: &std::path::Path,
) -> Result<(), String> {
    use objc2_app_kit::{NSApplication, NSBitmapImageFileType};
    use objc2_foundation::NSDictionary;

    let mtm = MainThreadMarker::new().ok_or("must run on main thread")?;
    let _app = NSApplication::sharedApplication(mtm);
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

    let mut sim =
        exact_game_core::Sim::new::<exact_game_plant_life::contract_hud::ContractWindowed>(
            exact_game_plant_life::Args::default(),
            exact_game_plant_life::SEED,
            exact_game_plant_life::IDENTITY,
        )
        .map_err(|e| format!("{e:?}"))?;
    sim.step(1);
    let json = exact_game_plant_life::contract_hud::hud_json_from_sim(
        &sim,
        "Planted Carrot — click Shop to buy more seeds",
    );

    let overlay = AppKitContractOverlay::new(contract_source)?;
    let bounds = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1200.0, 760.0));
    let root = ExactHudRootView::new(mtm, bounds);
    // Give root a subtle garden-green backdrop for the standalone audit PNG.
    if let Some(layer) = root.layer() {
        let bg = cg_color([0.36, 0.56, 0.34, 1.0]);
        layer.setBackgroundColor(Some(&bg));
    }
    {
        let mut st = overlay.shared.borrow_mut();
        st.root = Some(root.clone());
        st.session.set_viewport(1200.0, 760.0);
        st.session.set_world_record(&json)?;
    }

    let dump = |name: &str| -> Result<(), String> {
        sync_views(&overlay.shared);
        {
            let st = overlay.shared.borrow();
            let mut truncated = 0usize;
            for (&id, view) in &st.views {
                if let Ok(lbl) = view.clone().downcast::<NSTextField>() {
                    let fit: NSSize = unsafe { msg_send![&lbl, fittingSize] };
                    let fr = lbl.frame();
                    let s = lbl.stringValue().to_string();
                    if fit.width > fr.size.width + 0.5 || fit.height > fr.size.height + 0.5 {
                        truncated += 1;
                        println!(
                            "  [TRUNC {name}] id={id:?} text={s:?} frame=({:.1}x{:.1}) fit=({:.1}x{:.1})",
                            fr.size.width, fr.size.height, fit.width, fit.height
                        );
                    }
                }
            }
            println!(
                "[AUDIT {name}] views={} truncated_labels={truncated}",
                st.views.len()
            );
        }
        let Some(rep) = root.bitmapImageRepForCachingDisplayInRect(bounds) else {
            return Err("bitmapImageRepForCachingDisplayInRect returned nil".into());
        };
        root.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        let empty_props: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
        let data = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &empty_props)
        }
        .ok_or("PNG representation returned nil")?;
        let path = out_dir.join(format!("{name}.png"));
        std::fs::write(&path, data.to_vec()).map_err(|e| e.to_string())?;
        println!("wrote {}", path.display());
        Ok(())
    };

    dump("hud-default")?;

    // Open each drawer via real Contract button presses and verify zero truncation.
    for (tab_id, out_name) in [
        ("tab-shop", "hud-shop"),
        ("tab-bag", "hud-bag"),
        ("tab-market", "hud-market"),
        ("tab-garden", "hud-garden"),
    ] {
        let tab = {
            let mut st = overlay.shared.borrow_mut();
            let nodes = st.session.layout()?;
            nodes
                .into_iter()
                .find(|n| n.test_id.as_deref() == Some(tab_id))
                .map(|n| n.id)
                .ok_or_else(|| format!("missing {tab_id}"))?
        };
        handle_button_press(&overlay.shared, tab);
        dump(out_name)?;
    }
    Ok(())
}

/// AppKit Contract UI overlay mounted on top of the Direct Metal game window.
pub struct AppKitContractOverlay {
    shared: Rc<RefCell<SharedState>>,
}

impl AppKitContractOverlay {
    /// Compiles and boots `contract_source` using the real AppKit SF Pro measurer.
    pub fn new(contract_source: &str) -> Result<Self, String> {
        let session = ContractSession::boot(
            contract_source,
            Box::new(AppKitTextMeasurer),
            [1200.0, 760.0],
        )?;
        Ok(Self {
            shared: Rc::new(RefCell::new(SharedState {
                session,
                post: None,
                root: None,
                views: HashMap::new(),
                kinds: HashMap::new(),
            })),
        })
    }
}

impl Overlay for AppKitContractOverlay {
    fn attach(&mut self, window: Arc<Window>, post: PostFn) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return;
        };
        // SAFETY: winit guarantees `ns_view` is a live `NSView` on the main thread.
        let host_view: &NSView = unsafe { &*(appkit.ns_view.as_ptr() as *const NSView) };
        host_view.setWantsLayer(true);
        let bounds = host_view.bounds();
        let root = ExactHudRootView::new(mtm, bounds);
        host_view.addSubview(&root);

        {
            let mut st = self.shared.borrow_mut();
            st.post = Some(post);
            st.root = Some(root);
            st.session
                .set_viewport(bounds.size.width as f32, bounds.size.height as f32);
        }
        sync_views(&self.shared);
    }

    fn resize(&mut self, points: [f32; 2], _scale: f64) {
        {
            let mut st = self.shared.borrow_mut();
            st.session.set_viewport(points[0], points[1]);
            if let Some(root) = st.root.as_ref() {
                root.setFrame(NSRect::new(
                    NSPoint::new(0.0, 0.0),
                    NSSize::new(CGFloat::from(points[0]), CGFloat::from(points[1])),
                ));
            }
        }
        sync_views(&self.shared);
    }

    fn record(&mut self, json: &str) {
        let changed = {
            let mut st = self.shared.borrow_mut();
            match st.session.set_world_record(json) {
                Ok(changed) => changed,
                Err(err) => {
                    eprintln!("contract surface record error: {err}");
                    false
                }
            }
        };
        if changed {
            sync_views(&self.shared);
        }
    }

    fn detach(&mut self) {
        let mut st = self.shared.borrow_mut();
        st.post = None;
        for (_, v) in st.views.drain() {
            v.removeFromSuperview();
        }
        st.kinds.clear();
        if let Some(root) = st.root.take() {
            root.removeFromSuperview();
        }
    }
}
