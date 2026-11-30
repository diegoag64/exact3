use super::*;

struct FakeTypedHost {
    recorded: Vec<BiDiCommand>,
}

impl WebViewAutomationHost for FakeTypedHost {
    fn execute_bidi(
        &mut self,
        _handle: WebViewHandle,
        command: BiDiCommand,
    ) -> Result<Json, AutomationError> {
        self.recorded.push(command);
        Ok(json!({"ok": true}))
    }
}

#[test]
fn all_nine_bidi_commands_dispatch_through_typed_trait_with_grant() {
    schema().validate().unwrap();
    let mut host = FakeTypedHost { recorded: vec![] };
    let mut grants = SessionGrants::default();
    grants.capabilities.insert(GRANT_AUTOMATION.into());
    let h = WebViewHandle {
        session_id: 1,
        generation: 1,
        view_id: 1,
    };
    for cmd in [
        BiDiCommand::Navigate {
            url: "https://app.example".into(),
        },
        BiDiCommand::Evaluate {
            expression: "document.title".into(),
        },
        BiDiCommand::QuerySelector {
            selector: "#main".into(),
        },
        BiDiCommand::Click {
            selector: "button".into(),
        },
        BiDiCommand::TypeText {
            selector: "input".into(),
            text: "hi".into(),
        },
        BiDiCommand::Screenshot,
        BiDiCommand::GetCookies,
        BiDiCommand::SetNetworkIntercept {
            pattern: "*".into(),
            enabled: true,
        },
        BiDiCommand::ReadConsoleLogs,
    ] {
        dispatch_bidi(&mut host, &grants, h, cmd).unwrap();
    }
    assert_eq!(host.recorded.len(), 9);
}

#[test]
fn seeded_refuses_missing_automation_grant_and_empty_selector() {
    let mut host = FakeTypedHost { recorded: vec![] };
    let empty = SessionGrants::default();
    let h = WebViewHandle {
        session_id: 1,
        generation: 1,
        view_id: 1,
    };
    assert_eq!(
        dispatch_bidi(&mut host, &empty, h, BiDiCommand::Screenshot),
        Err(AutomationError::GrantDenied)
    );
    let mut grants = SessionGrants::default();
    grants.capabilities.insert(GRANT_AUTOMATION.into());
    assert_eq!(
        dispatch_bidi(
            &mut host,
            &grants,
            h,
            BiDiCommand::Click {
                selector: "  ".into()
            }
        ),
        Err(AutomationError::EmptySelector)
    );
}
