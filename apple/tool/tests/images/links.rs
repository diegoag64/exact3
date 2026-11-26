#[allow(dead_code)]
#[path = "../../src/build/swift_hooks.rs"]
mod swift_hooks;

pub(super) fn loader_links(development: bool) -> String {
    let mut source = include_str!("LoaderHost.swift").to_owned();
    swift_hooks::SwiftHooks {
        appearance: false,
        heading: false,
        text_styles: false,
        typography: false,
        button: false,
        field: false,
        field_input: false,
        vectors: false,
        hrefs: false,
        images: true,
        hover: false,
        visual_effects: false,
        document_head: false,
        test_identifiers: false,
        accessibility: false,
        scroll: false,
        viewport: false,
        clock: false,
        alerts: false,
        captured_shown: false,
        captured_clock: false,
        canvas_field_events: false,
        resident: false,
        development,
        observation: false,
        tabs_acceptance: false,
        navigation_acceptance: false,
        appearance_acceptance: false,
        alerts_acceptance: false,
        fields_acceptance: false,
        image_acceptance: false,
        list_acceptance: false,
        image_accessibility_acceptance: false,
        accessibility_acceptance: false,
        vector_acceptance: false,
        scene_admission_acceptance: false,
        canvas_acceptance: false,
        captured_input_acceptance: false,
        nested_paging_fixture: false,
        dialog_access_fixture: false,
        nav_pop_acceptance: false,
        native_callback_acceptance: false,
    }
    .emit(&mut source);
    source
}
