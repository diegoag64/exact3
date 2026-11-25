use std::fmt::Write;

/// Optional Swift host hooks emitted into generated `Links.swift`.
///
/// Unselected features and acceptance suites compile to `@inline(__always)` empty
/// methods so `-Osize -whole-module-optimization` removes their call sites without
/// scattering `#if` guards through `SessionView`.
pub(super) struct SwiftHooks {
    pub appearance: bool,
    pub heading: bool,
    pub text_styles: bool,
    pub typography: bool,
    pub button: bool,
    pub field: bool,
    pub vectors: bool,
    pub hrefs: bool,
    pub images: bool,
    pub hover: bool,
    pub visual_effects: bool,
    pub document_head: bool,
    pub test_identifiers: bool,
    pub accessibility: bool,
    pub scroll: bool,
    pub viewport: bool,
    pub clock: bool,
    pub resident: bool,
    pub tabs_acceptance: bool,
    pub navigation_acceptance: bool,
    pub appearance_acceptance: bool,
    pub alerts_acceptance: bool,
    pub fields_acceptance: bool,
    pub image_acceptance: bool,
    pub list_acceptance: bool,
    pub image_accessibility_acceptance: bool,
    pub accessibility_acceptance: bool,
    pub vector_acceptance: bool,
    pub scene_admission_acceptance: bool,
    pub canvas_acceptance: bool,
    pub canvas_development: bool,
}

impl SwiftHooks {
    pub(super) fn has_acceptance(&self) -> bool {
        self.tabs_acceptance
            || self.navigation_acceptance
            || self.appearance_acceptance
            || self.alerts_acceptance
            || self.fields_acceptance
            || self.image_acceptance
            || self.list_acceptance
            || self.image_accessibility_acceptance
            || self.accessibility_acceptance
            || self.scene_admission_acceptance
            || self.canvas_acceptance
    }

    pub(super) fn emit(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "typealias PlatformControl = {}\ntypealias PlatformScroll = {}\ntypealias PlatformBox = {}\ntypealias PlatformLabel = {}",
            if self.appearance {
                "SceneControl"
            } else {
                "UIControl"
            },
            if self.appearance {
                "SceneScroll"
            } else {
                "UIScrollView"
            },
            if self.appearance {
                "SceneBox"
            } else {
                "UIView"
            },
            if self.typography {
                "TypographyLabel"
            } else if self.button || self.field {
                "ControlLabel"
            } else {
                "UILabel"
            }
        );
        out.push_str("extension SessionView {\n");
        let _ = writeln!(
            out,
            "  @inline(__always) func controlFace(_ id: UInt32) {{ {} {} }}",
            if self.field { "fieldFace(id);" } else { "" },
            if self.button { "buttonFace(id)" } else { "" }
        );
        if !self.text_styles {
            out.push_str("  @inline(__always) func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont { font }\n");
            out.push_str("  @inline(__always) func styleText(_ label: UILabel, _ id: UInt32) {}\n");
        }
        if !self.appearance {
            out.push_str("  @inline(__always) func style(_ id: UInt32) {}\n");
            out.push_str("  @inline(__always) func refreshAppearance() {}\n");
            out.push_str("  @inline(__always) func mountOrder(_ roots: [UInt32]) -> [UInt32] { snapshot?.subtree(roots) ?? [] }\n");
        }
        if !self.heading {
            out.push_str("  @inline(__always) func headingFont(_ id: UInt32) -> UIFont? { nil }\n");
        }
        self.emit_feature_hooks(out);
        self.emit_acceptance_hooks(out);
        out.push_str("}\n");
    }

    fn emit_feature_hooks(&self, out: &mut String) {
        if self.vectors {
            out.push_str("  @inline(__always) func addVectorTouched(_ touched: inout Set<UInt32>, _ revision: Revision, _ snapshot: Snapshot) {\n");
            out.push_str("    touched.formUnion(vectorRoots(revision.vectors.map { $0.node }))\n");
            if self.vector_acceptance {
                out.push_str("    if seeded(\"vector-extra-work\") { touched.formUnion(vectorRoots(snapshot.all)) }\n");
            }
            out.push_str("  }\n");
        } else {
            out.push_str("  @inline(__always) func loadVectorsIfNeeded() throws {}\n");
            out.push_str("  @inline(__always) func vectorFace(_ id: UInt32) {}\n");
            out.push_str("  @inline(__always) func addVectorTouched(_ touched: inout Set<UInt32>, _ revision: Revision, _ snapshot: Snapshot) {}\n");
        }
        if !self.vector_acceptance {
            out.push_str("  @inline(__always) func vectorAccessibilitySeed(_ view: UIView) {}\n");
        }
        if !self.hrefs {
            out.push_str("  @inline(__always) func hrefFace(_ id: UInt32) {}\n");
            out.push_str("  @inline(__always) @discardableResult func followHref(_ id: UInt32) -> Bool { false }\n");
        }
        if !self.images {
            out.push_str("  @inline(__always) func imageFace(_ id: UInt32) {}\n");
            out.push_str("  @inline(__always) func refreshImages() {}\n");
        }
        if !self.hover {
            out.push_str(
                "  @inline(__always) func updateHover(_ view: UIView, _ node: ExactSceneNode) {}\n",
            );
        }
        if !self.visual_effects {
            out.push_str("  @inline(__always) func applyNativeAppearances(_ touched: Set<UInt32>, _ gates: Set<UInt32>) {}\n");
        }
        if !self.document_head {
            out.push_str("  @inline(__always) func presentDocumentTitle() {}\n");
            out.push_str("  @inline(__always) func updateDocumentTitle(whole: Bool, rootsChanged: Bool, reordered: [UInt32], revision: Revision) {}\n");
        }
        if !self.test_identifiers {
            out.push_str(
                "  @inline(__always) func testIdentifier(_ id: UInt32) -> String? { nil }\n",
            );
            out.push_str("  @inline(__always) func updateTestIdentifier(_ id: UInt32) {}\n");
            out.push_str("  @inline(__always) func syncTestIdentifiers(_ session: UnsafeMutableRawPointer) {}\n");
        }
        if !self.accessibility {
            out.push_str("  @inline(__always) func presentAccess(_ view: UIView, _ id: UInt32, inert: @autoclosure () -> Bool? = nil) {}\n");
            out.push_str("  @inline(__always) func announceModal() {}\n");
        }
        if !(self.scroll && self.viewport) {
            out.push_str("  @inline(__always) func locateScrollInset(_ id: UInt32, under parent: UIView) {}\n");
        }
        if !(self.scene_admission_acceptance && self.viewport) {
            out.push_str("  @inline(__always) func captureViewportFrame(_ revision: UInt64) {}\n");
        }
    }

    fn emit_acceptance_hooks(&self, out: &mut String) {
        let suites = [
            (self.tabs_acceptance, "--tabs-suite", "TabChecks"),
            (
                self.navigation_acceptance,
                "--navigation-suite",
                "NavigationChecks",
            ),
            (
                self.appearance_acceptance,
                "--appearance-suite",
                "AppearanceChecks",
            ),
            (self.alerts_acceptance, "--alerts-suite", "AlertChecks"),
            (self.fields_acceptance, "--fields-suite", "FieldChecks"),
            (self.image_acceptance, "--image-suite", "ImageProductChecks"),
            (self.list_acceptance, "--list-suite", "ListChecks"),
            (
                self.image_accessibility_acceptance,
                "--image-accessibility-suite",
                "MixedChecks",
            ),
            (
                self.accessibility_acceptance,
                "--accessibility-suite",
                "AccessibilityChecks",
            ),
        ];
        if suites.iter().any(|(enabled, _, _)| *enabled) {
            out.push_str("  func attachAcceptanceSuites() {\n");
            for (enabled, flag, class) in suites {
                if enabled {
                    let _ = writeln!(
                        out,
                        "    if acceptanceSuite({class}.self) == nil && CommandLine.arguments.contains(\"{flag}\") {{ acceptanceSuites.append({class}(self)) }}"
                    );
                }
            }
            out.push_str("  }\n");
        } else {
            out.push_str("  @inline(__always) func attachAcceptanceSuites() {}\n");
        }
        if self.navigation_acceptance {
            out.push_str("  func notifyLateScrollFrame() { acceptanceSuite(NavigationChecks.self)?.captureFirstLateScrollFrame() }\n");
            out.push_str("  func notifyExternalHrefCompleted(_ destination: String, _ opened: Bool) { acceptanceSuite(NavigationChecks.self)?.externalCompleted(destination, opened) }\n");
        } else {
            out.push_str("  @inline(__always) func notifyLateScrollFrame() {}\n");
            out.push_str("  @inline(__always) func notifyExternalHrefCompleted(_ destination: String, _ opened: Bool) {}\n");
        }
        if self.list_acceptance {
            out.push_str("  func listPostsClose() -> Bool { acceptanceSuite(ListChecks.self)?.postsClose == true }\n");
            let armed = if self.clock {
                "wake.timer != nil"
            } else {
                "false"
            };
            let _ = writeln!(
                out,
                "  func recordListCloseWake() {{ acceptanceSuite(ListChecks.self)?.recordCloseWake({armed}) }}"
            );
        } else {
            out.push_str("  @inline(__always) func listPostsClose() -> Bool { false }\n");
            out.push_str("  @inline(__always) func recordListCloseWake() {}\n");
        }
        if self.images {
            if self.image_acceptance {
                out.push_str("  func configureImageMountProbe(_ view: SceneImageView) {\n");
                out.push_str(
                    "    view.mountProbe = acceptanceSuite(ImageProductChecks.self)?.mountProbe\n",
                );
                out.push_str("    view.mountProbe?.configured(view)\n");
                out.push_str("  }\n");
            } else {
                out.push_str("  @inline(__always) func configureImageMountProbe(_ view: SceneImageView) {}\n");
            }
        }
        if self.canvas_acceptance {
            out.push_str("  var canvasPixels: ResidentCanvasPixels {\n");
            out.push_str("    if let existing = acceptanceSuite(ResidentCanvasPixels.self) { return existing }\n");
            out.push_str("    let created = ResidentCanvasPixels(self)\n");
            out.push_str("    acceptanceSuites.append(created)\n");
            out.push_str("    return created\n");
            out.push_str("  }\n");
            out.push_str("  func seedCanvasRevision(_ revision: inout Revision) {\n");
            out.push_str("    if canvasPixels.refuseNextDrawing(revision) { revision = Revision(exact_revision_wrong_base(revision.raw)!) }\n");
            out.push_str("  }\n");
            out.push_str("  func notifyCanvasPublished() { canvasPixels.published() }\n");
            out.push_str(
                "  func notifyCanvasRefused(_ error: Error) { canvasPixels.refused(error) }\n",
            );
        } else {
            out.push_str(
                "  @inline(__always) func seedCanvasRevision(_ revision: inout Revision) {}\n",
            );
            out.push_str("  @inline(__always) func notifyCanvasPublished() {}\n");
            out.push_str("  @inline(__always) func notifyCanvasRefused(_ error: Error) {}\n");
        }
        if self.canvas_acceptance && self.images && self.resident {
            out.push_str(
                "  func exerciseDeferredCanvasOpen() { canvasPixels.exerciseDeferredOpen() }\n",
            );
        } else {
            out.push_str("  @inline(__always) func exerciseDeferredCanvasOpen() {}\n");
        }
        if self.canvas_acceptance && self.canvas_development {
            out.push_str(
                "  func seedCanvasSideCopies() -> Bool { canvasPixels.seedSideCopies() }\n",
            );
        } else {
            out.push_str("  @inline(__always) func seedCanvasSideCopies() -> Bool { false }\n");
        }
        if self.canvas_acceptance && self.images {
            out.push_str("  func notifyCanvasImageMountAcknowledged() { canvasPixels.acknowledgedImageMount() }\n");
        } else {
            out.push_str("  @inline(__always) func notifyCanvasImageMountAcknowledged() {}\n");
        }
    }
}

pub(super) fn scene_headers(
    scene_admission: bool,
    vectors: bool,
    native_hints: bool,
    typography: bool,
    images: bool,
) -> (&'static str, &'static str) {
    if scene_admission {
        if vectors {
            exact_scene_images::VECTORS_ADMISSION_HEADERS
        } else {
            exact_scene::ADMISSION_HEADERS[usize::from(images)]
        }
    } else if vectors && native_hints {
        (
            exact_scene_images::VECTORS_NATIVE_C_HEADER,
            exact_scene_images::VECTORS_NATIVE_SWIFT,
        )
    } else if vectors && typography {
        (
            exact_scene_images::VECTORS_TYPOGRAPHY_C_HEADER,
            exact_scene_images::VECTORS_TYPOGRAPHY_SWIFT,
        )
    } else if vectors {
        (
            exact_scene_images::VECTORS_C_HEADER,
            exact_scene_images::VECTORS_SWIFT,
        )
    } else if native_hints && images {
        (
            exact_scene::NATIVE_IMAGES_C_HEADER,
            exact_scene::NATIVE_IMAGES_SWIFT,
        )
    } else if native_hints {
        (exact_scene::NATIVE_C_HEADER, exact_scene::NATIVE_SWIFT)
    } else if typography && images {
        (
            exact_scene_images::TYPOGRAPHY_C_HEADER,
            exact_scene_images::TYPOGRAPHY_SWIFT,
        )
    } else if typography {
        (
            exact_scene::TYPOGRAPHY_C_HEADER,
            exact_scene::TYPOGRAPHY_SWIFT,
        )
    } else if images {
        (exact_scene_images::C_HEADER, exact_scene_images::SWIFT)
    } else {
        (exact_scene::C_HEADER, exact_scene::SWIFT)
    }
}
