#[derive(Clone, Copy)]
pub(super) struct CapturedInputs {
    pub clock: bool,
    pub shown: bool,
}

pub(super) struct LinkSelection {
    pub native: bool,
    pub reports: bool,
    pub development: bool,
    pub inspect: bool,
    pub companion: bool,
    pub accessible: bool,
}

impl CapturedInputs {
    pub fn for_plan(
        plan: &exact_plan::Plan,
        clock: bool,
        scroll: bool,
        companion: bool,
        dialogs: bool,
    ) -> Option<Self> {
        use exact_plan::EventKind;
        let shown = dialogs
            || crate::selection::alerts(plan)
            || crate::selection::hrefs(plan)
            || crate::selection::native(plan, "Field")
            || plan.handlers.iter().any(|h| {
                matches!(
                    h.event,
                    EventKind::Press
                        | EventKind::Input
                        | EventKind::Change
                        | EventKind::Key
                        | EventKind::Hover
                )
            });
        (clock || shown || scroll || companion).then_some(Self { clock, shown })
    }

    pub fn prefix(self) -> &'static str {
        "exact_clock_shown_"
    }

    pub fn image_prefix(self) -> &'static str {
        "exact_images_clock_shown_"
    }

    pub fn emit_identifiers(self, header: &mut String, swift: &mut String) {
        let symbol = format!("{}identifiers", self.prefix());
        *header += &format!(
            "ExactIdentifierCursor *{symbol}(void *, ExactIdentifierCursor *, void *, ExactIdentifierReceive);\n"
        );
        *swift += &format!("let exact_session_identifiers = {symbol}\n");
    }

    pub fn emit(
        self,
        header: &mut String,
        swift: &mut String,
        LinkSelection {
            native,
            reports,
            development,
            inspect,
            companion,
            accessible,
        }: LinkSelection,
    ) {
        let mut emit = |selected, name: &str, result: &str, args: &str| {
            if selected {
                let override_ = matches!(
                    name,
                    "take"
                        | "free"
                        | "acknowledge"
                        | "refuse"
                        | "press"
                        | "text"
                        | "native"
                        | "run"
                        | "run_shown"
                        | "shown_identity"
                        | "wake"
                );
                let mut symbol = format!(
                    "{}{name}",
                    if companion && override_ {
                        self.image_prefix()
                    } else {
                        self.prefix()
                    }
                );
                if companion && accessible && name == "take" {
                    symbol += "_accessible";
                }
                *header += &format!("{result} {symbol}({args});\n");
                *swift += &format!("let exact_session_{name} = {symbol}\n");
            }
        };
        emit(true, "open", "bool", "void *, const uint8_t *, size_t");
        emit(true, "resize", "bool", "void *, float, float, float");
        emit(true, "back", "bool", "void *");
        emit(true, "run", "bool", "void *");
        emit(true, "take", "void *", "void *");
        emit(true, "free", "void", "void *");
        emit(true, "error", "const uint8_t *", "void *, size_t *");
        emit(true, "url", "const uint8_t *", "void *, size_t *");
        emit(
            true,
            "acknowledge",
            "bool",
            "void *, const ExactSceneAcknowledgement *",
        );
        emit(
            true,
            "refuse",
            "bool",
            "void *, const ExactSceneAcknowledgement *",
        );
        emit(
            inspect || development,
            "drive",
            "const uint8_t *",
            "void *, const uint8_t *, size_t, size_t *",
        );
        emit(true, "fixtures", "bool", "void *, const uint8_t *, size_t");
        emit(
            development,
            "development_sites",
            "bool",
            "void *, const uint8_t *, size_t",
        );
        emit(
            reports,
            "scrolled",
            "bool",
            "void *, uint64_t, uint32_t, const ExactSceneTarget *, double",
        );
        emit(
            native && self.shown,
            "native",
            "bool",
            "void *, const ExactSceneTarget *, const ExactShownIdentity *, uint32_t, uint64_t, const uint8_t *, size_t, bool *",
        );
        emit(
            native,
            "native_decision",
            "bool",
            "void *, ExactSceneNativeDecision *",
        );
        emit(
            native,
            "resize_with_insets",
            "int32_t",
            "void *, float, float, float, ExactSafeAreaInsets",
        );
        emit(native, "viewport_cover", "bool", "void *");
        emit(native, "viewport_layout_pass", "uint64_t", "void *");
        emit(self.clock, "live_clock", "bool", "void *, ExactNow");
        if self.clock {
            emit(
                true,
                "deadline",
                "bool",
                "void *, double, double *, double *, ExactArmedDeadline **",
            );
            emit(
                true,
                "wake",
                "bool",
                "void *, const ExactArmedDeadline *, double, bool *",
            );
        }
        if self.shown {
            emit(
                native,
                "alert_target",
                "bool",
                "void *, const ExactSceneTarget *",
            );
            emit(true, "run_shown", "bool", "void *, bool *");
            emit(true, "shown_identity", "ExactShownIdentity *", "void *");
            emit(
                true,
                "press",
                "bool",
                "void *, const ExactSceneTarget *, const ExactShownIdentity *, bool *",
            );
            emit(true, "text", "bool", "void *, const ExactSceneTarget *, const ExactShownIdentity *, const uint8_t *, size_t, bool *");
        }
        if companion {
            let prefix = self.image_prefix();
            if reports {
                *header += &format!(
                    "bool {prefix}scrolled(void *, uint64_t, const ExactSceneTarget *, double);\n"
                );
                *swift += &format!("let exact_images_scrolled = {prefix}scrolled\n");
            }
            *header += &format!("bool {prefix}sizes(void *, const ExactSceneNaturalImageSize *, size_t, const uint8_t *, size_t);\n");
            *swift += &format!("let exact_images_sizes = {prefix}sizes\n");
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct DialogEntries {
    prefix: &'static str,
    pub commands: bool,
    pub guards: bool,
    resident: bool,
}

impl DialogEntries {
    pub fn for_plan(
        plan: &exact_plan::Plan,
        canvas: bool,
        resident: bool,
        companion: bool,
    ) -> Option<Self> {
        if canvas {
            return None;
        }
        // The resident executable is shared by stamped plans. Its constructor selects
        // the carrier from the delivered plan before the first open.
        let commands = resident || exact_engine_interim::dialog_commands_required(plan);
        let guards = resident || exact_engine_interim::back_guards_required(plan);
        (commands || guards).then_some(Self {
            prefix: if companion {
                "exact_images_clock_shown_"
            } else {
                "exact_clock_shown_"
            },
            commands,
            guards,
            resident,
        })
    }

    pub fn emit(self, create: &mut String, header: &mut String, swift: &mut String) {
        let prefix = self.prefix;
        if !self.resident {
            create.push_str(if self.commands {
                "_dialogs"
            } else {
                "_back_guards"
            });
        }
        if self.commands {
            *header += &format!(
                "bool {prefix}acknowledge_dialogs(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, bool));\n\
                 void {prefix}set_presented_dialogs(void *, const uint32_t *, size_t);\n"
            );
            *swift += &format!(
                "let takeDialogCommands = {prefix}acknowledge_dialogs\n\
                 let publishDialogStack = {prefix}set_presented_dialogs\n"
            );
        }
    }
}

#[test]
fn dialog_products_select_their_constructor_and_acknowledgement_together() {
    let compile = |path| contract::compile_path(&crate::root().join(path)).unwrap();
    let ordinary = compile("apple/tool/tests/navigation_forms/dialog_commands.contract");
    let forms = compile("apps/navigation-forms/app.contract");
    let hello = compile("apps/hello/app.contract");
    assert!(DialogEntries::for_plan(&hello, false, false, false).is_none());
    assert!(DialogEntries::for_plan(&forms, true, false, false).is_none());
    assert!(crate::selection::native(&forms, "Image"));
    assert!(!crate::selection::native(&ordinary, "Image"));
    for (plan, companion, prefix) in [
        (&ordinary, false, "exact_clock_shown_"),
        (&forms, true, "exact_images_clock_shown_"),
    ] {
        let dialogs = DialogEntries::for_plan(plan, false, false, companion)
            .expect("each publication selects its own dialog acknowledgement");
        let mut create = format!("{prefix}create_styled_inputs");
        let mut header = String::new();
        let mut swift = String::new();
        dialogs.emit(&mut create, &mut header, &mut swift);
        assert_eq!(create, format!("{prefix}create_styled_inputs_dialogs"));
        assert!(header.contains(&format!("{prefix}acknowledge_dialogs")));
        assert!(header.contains(&format!("{prefix}set_presented_dialogs")));
        assert_eq!(
            swift,
            format!(
                "let takeDialogCommands = {prefix}acknowledge_dialogs\n\
                     let publishDialogStack = {prefix}set_presented_dialogs\n"
            )
        );
    }
}

#[test]
fn back_guard_products_use_the_ordinary_acknowledgement() {
    let plan = contract::compile(include_str!(
        "../../tests/navigation_forms/guard_only.contract"
    ))
    .unwrap();
    for (companion, prefix) in [
        (false, "exact_clock_shown_"),
        (true, "exact_images_clock_shown_"),
    ] {
        let selected = DialogEntries::for_plan(&plan, false, false, companion).unwrap();
        assert!(selected.guards && !selected.commands);
        for kind in [
            "create",
            "create_styled",
            "create_inputs",
            "create_styled_inputs",
        ] {
            let mut constructor = format!("{prefix}{kind}");
            let mut header = String::new();
            let mut swift = String::new();
            selected.emit(&mut constructor, &mut header, &mut swift);
            assert_eq!(constructor, format!("{prefix}{kind}_back_guards"));
            assert!(header.is_empty() && swift.is_empty());
        }
    }
}

pub(super) fn emit_field_entries(
    header: &mut String,
    swift: &mut String,
    canvas: bool,
    selected: Option<CapturedInputs>,
    companion: bool,
    submit: bool,
    image_queue_probe: bool,
) {
    let prefix = if canvas {
        "exact_canvas_"
    } else {
        let inputs = selected.expect("a UIKit field selects the shown-input session");
        if companion {
            inputs.image_prefix()
        } else {
            inputs.prefix()
        }
    };
    *header += &format!("bool {prefix}field_edit_queued(void *, uint32_t, uint32_t);\n");
    if image_queue_probe {
        assert!(companion && !canvas);
        *header += "bool exact_clock_shown_field_edit_queued(void *, uint32_t, uint32_t);\n";
        *swift += &format!(
            "let exact_session_field_edit_queued = argument(\"--applier-seed\") == \"image-field-engine-only\" ? exact_clock_shown_field_edit_queued : {prefix}field_edit_queued\n"
        );
    } else {
        *swift += &format!("let exact_session_field_edit_queued = {prefix}field_edit_queued\n");
    }
    if !submit {
        *swift += "extension SessionView { func rememberFieldDelivery(_ id: UInt32, _ value: String) {}; func settleFieldDelivery(_ id: UInt32, _ field: UITextField) {} }\n";
        return;
    }
    let symbol = if canvas {
        "exact_canvas_post_submit".into()
    } else {
        format!("{prefix}submit")
    };
    *header += &format!(
        "bool {symbol}(void *, const ExactSceneTarget *, const ExactShownIdentity *, bool *);\n"
    );
    *swift += &format!("let postFieldSubmit = {symbol}\n");
}

pub(super) fn emit_installers(
    header: &mut String,
    swift: &mut String,
    canvas: bool,
    resident: bool,
    selected: [bool; 4],
) {
    if !selected.contains(&true) {
        return;
    }
    let prefix = if canvas {
        "exact_canvas_"
    } else {
        "exact_clock_shown_"
    };
    let calls = selected
        .into_iter()
        .zip([
            "install_field_policy",
            "install_field_submit",
            "install_key_receiver",
            "install_hover_receiver",
        ])
        .filter(|(selected, _)| *selected)
        .map(|(_, name)| {
            *header += &format!("bool {prefix}{name}(void *);\n");
            let install = format!("{prefix}{name}(session)");
            if resident && name == "install_field_submit" {
                format!(
                    "(Bundle.main.object(forInfoDictionaryKey: \"{}\") as? Bool != true || {install})",
                    super::FIELD_SUBMIT_KEY,
                )
            } else {
                install
            }
        })
        .collect::<Vec<_>>()
        .join(" && ");
    *swift += &format!(
        "func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool {{ {calls} }}\n"
    );
}

// Compile the same flags and select the same piece as the link. The companion cases
// still carry a clock-capable runner even when the plan selects no wake handler.
pub(super) fn check_clock(
    clock: bool,
    capture: Option<CapturedInputs>,
    archive: &str,
    args: &[String],
) -> crate::Result<()> {
    let defines = |flag| {
        args.windows(2)
            .any(|pair| pair[0] == "-D" && pair[1] == flag)
    };
    if defines("CLOCK") != clock
        || defines("CAPTURED_CLOCK") != clock
        || capture.is_some_and(|capture| capture.clock != clock)
        || match archive {
            "image_reports" => false,
            "images" | "inputs" | "vectors" => !clock,
            _ => clock,
        }
    {
        return Err(format!(
            "Swift clock and {archive} archive disagree with the plan clock selection"
        )
        .into());
    }
    Ok(())
}

#[test]
fn compile_clock_check_refuses_divergent_flags_and_archives() {
    let flags = crate::strings(&["-D", "CLOCK", "-D", "CAPTURED_CLOCK"]);
    let inputs = Some(CapturedInputs {
        clock: true,
        shown: true,
    });
    assert!(check_clock(true, inputs, "inputs", &flags).is_ok());
    let wrong_swift = check_clock(true, inputs, "inputs", &flags[..2]).unwrap_err();
    assert!(wrong_swift
        .to_string()
        .contains("disagree with the plan clock selection"));
    let wrong_archive = check_clock(true, inputs, "shown", &flags).unwrap_err();
    assert!(wrong_archive
        .to_string()
        .contains("disagree with the plan clock selection"));
    assert!(check_clock(false, None, "images_shown", &[]).is_ok());
    assert!(check_clock(false, None, "vectors", &[])
        .unwrap_err()
        .to_string()
        .contains("disagree with the plan clock selection"));
}

#[cfg(test)]
#[path = "guard_selection_tests.rs"]
mod guard_selection;

#[cfg(test)]
mod turn_record_selection {
    use super::*;

    fn emit(clock: bool, companion: bool, inspect: bool, development: bool) -> (String, String) {
        let mut header = String::new();
        let mut swift = String::new();
        CapturedInputs { clock, shown: true }.emit(
            &mut header,
            &mut swift,
            LinkSelection {
                native: true,
                reports: companion,
                development,
                inspect,
                companion,
                accessible: companion,
            },
        );
        (header, swift)
    }

    fn drive_links((header, swift): &(String, String)) -> (bool, bool) {
        (
            header.lines().any(|line| line.contains("_drive(")),
            swift
                .lines()
                .any(|line| line.starts_with("let exact_session_drive = ")),
        )
    }

    #[test]
    fn captured_products_select_turn_record_inspection_only_outside_device_release() {
        for clock in [false, true] {
            for companion in [false, true] {
                for (simulator, development) in [(false, false), (true, false), (false, true)] {
                    let selected = emit(clock, companion, simulator, development);
                    let (header, swift) = &selected;
                    assert!(
                        header.contains("_open(") && swift.contains("let exact_session_open = ")
                    );
                    assert_eq!(header.contains("_deadline("), clock);
                    assert_eq!(swift.contains("let exact_images_sizes = "), companion);
                    let wanted = simulator || development;
                    assert_eq!(
                        drive_links(&selected),
                        (wanted, wanted),
                        "drive declaration and Swift binding: clock={clock}, companion={companion}, simulator={simulator}, development={development}"
                    );
                }
            }
        }
    }

    #[test]
    fn canvas_clock_links_do_not_emit_a_turn_record_reader() {
        use super::super::canvas::{self, CanvasProduct};

        for clock in [false, true] {
            let canvas = CanvasProduct {
                archive: Default::default(),
                rust_flags: String::new(),
                rust_features: String::new(),
                drawers: Vec::new(),
                fixture: false,
                images: false,
                clock,
                field_events: false,
                field_change: false,
                field_submit: false,
                field_keys: false,
                hover: false,
                accessibility_hidden: false,
                prompt_fields: false,
            };
            let mut header = canvas::header();
            let mut swift = String::new();
            canvas.emit_clock(&mut header, &mut swift);
            assert!(header.contains("#define ExactCanvas"));
            assert_eq!(header.contains("exact_canvas_deadline("), clock);
            assert_eq!(swift.contains("let exact_session_deadline = "), clock);
            assert_eq!(drive_links(&(header, swift)), (false, false));
        }
    }
}
