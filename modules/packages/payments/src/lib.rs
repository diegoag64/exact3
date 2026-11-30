//! `@exact/payments`: Apple Pay, Google Pay, and Web Payment Request over E4 scoped
//! bidirectional callbacks (removing hardcoded Google Pay `ENVIRONMENT_TEST` lock and
//! `sheet.rs`/`sheets.js`; LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PACKAGE_ID: &str = "@exact/payments";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PaymentEnvironment {
    Sandbox,
    Production,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WebPaymentCompleteStatus {
    Success,
    Fail,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentSheetRequest {
    pub environment: PaymentEnvironment,
    pub merchant_id: String,
    pub country_code: String,
    pub currency_code: String,
    pub total_minor_units: i64,
    pub supported_networks: Vec<String>,
    pub required_billing_fields: Vec<String>,
    pub required_shipping_fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaymentsError {
    Destroyed,
    Busy,
    InvalidRequest(String),
    ProductionRequiresMerchantId,
    UserCancelled,
}

pub fn validate_payment_request(req: &PaymentSheetRequest) -> Result<(), PaymentsError> {
    if req.country_code.len() != 2 || !req.country_code.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(PaymentsError::InvalidRequest(
            "country_code must be ISO-3166 alpha-2 uppercase".into(),
        ));
    }
    if req.currency_code.len() != 3 || !req.currency_code.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(PaymentsError::InvalidRequest(
            "currency_code must be ISO-4217 alpha-3 uppercase".into(),
        ));
    }
    if req.total_minor_units <= 0 {
        return Err(PaymentsError::InvalidRequest(
            "total_minor_units must be positive".into(),
        ));
    }
    if req.supported_networks.is_empty() {
        return Err(PaymentsError::InvalidRequest(
            "supported_networks must be non-empty".into(),
        ));
    }
    if req.environment == PaymentEnvironment::Production && req.merchant_id.trim().is_empty() {
        return Err(PaymentsError::ProductionRequiresMerchantId);
    }
    Ok(())
}

/// Session-scoped single-flight payment sheet state machine supporting production/sandbox
/// environments, bidirectional sheet updates, Web retry cancel -> `'fail'`, and `destroy()`.
#[derive(Default)]
pub struct PaymentsSession {
    destroyed: bool,
    active_sheet: Option<PaymentSheetRequest>,
    last_web_complete: Option<WebPaymentCompleteStatus>,
}

impl PaymentsSession {
    pub fn present(&mut self, req: PaymentSheetRequest) -> Result<(), PaymentsError> {
        if self.destroyed {
            return Err(PaymentsError::Destroyed);
        }
        if self.active_sheet.is_some() {
            return Err(PaymentsError::Busy);
        }
        validate_payment_request(&req)?;
        self.active_sheet = Some(req);
        Ok(())
    }

    pub fn update_total_from_callback(
        &mut self,
        new_total_minor: i64,
    ) -> Result<(), PaymentsError> {
        if new_total_minor <= 0 {
            return Err(PaymentsError::InvalidRequest(
                "total must stay positive".into(),
            ));
        }
        let sheet = self
            .active_sheet
            .as_mut()
            .ok_or(PaymentsError::UserCancelled)?;
        sheet.total_minor_units = new_total_minor;
        Ok(())
    }

    /// Cancelling a Web Payment Request `retry()` resolves `response.complete('fail')`.
    pub fn cancel_retry(&mut self) -> WebPaymentCompleteStatus {
        self.active_sheet = None;
        self.last_web_complete = Some(WebPaymentCompleteStatus::Fail);
        WebPaymentCompleteStatus::Fail
    }

    pub fn complete_success(&mut self) {
        self.active_sheet = None;
        self.last_web_complete = Some(WebPaymentCompleteStatus::Success);
    }

    pub fn active_environment(&self) -> Option<PaymentEnvironment> {
        self.active_sheet.as_ref().map(|s| s.environment)
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.active_sheet = None;
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc:
            "Apple Pay, Google Pay, and Web Payment Request with E4 bidirectional sheet callbacks."
                .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "PaymentToken".into(),
            fields: vec![FieldDecl {
                name: "tokenJson".into(),
                ty: TypeRef::String {
                    max_bytes: Some(16384),
                },
                optional: false,
                doc: "Encrypted processor payment token payload.".into(),
            }],
            doc: "Authorized payment token.".into(),
        }],
        enums: vec![EnumDecl {
            name: "PaymentEnvironment".into(),
            members: vec!["sandbox".into(), "production".into()],
            doc: "Explicit payment environment (never locked to test).".into(),
        }],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_payments_core".into(),
            shared_rust_core: Some("exact-pkg-payments".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "payments".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Payment sheet presentation and bidirectional shipping/method callbacks.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Web],
            targets: vec![
                supported(Target::Ios, "PassKitApplePay"),
                supported(Target::Macos, "PassKitApplePay"),
                supported(Target::Android, "GooglePayWalletClient"),
                supported(Target::Web, "WebPaymentRequest"),
                refused(Target::Tvos, "Payment sheet is unavailable on tvOS."),
                refused(Target::Linux, "Use web checkout on Linux desktop."),
                refused(Target::Windows, "Use web checkout on Windows desktop."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "requestPayment".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "environment".into(),
                ty: TypeRef::Named {
                    name: "PaymentEnvironment".into(),
                },
                optional: false,
                doc: "Sandbox or production payment environment.".into(),
            }],
            result: TypeRef::Named {
                name: "PaymentToken".into(),
            },
            errors: vec!["Busy".into(), "UserCancelled".into()],
            resources: vec![ResourceKey::new(PACKAGE_ID, "payment-sheet")],
            coordinators: vec![],
            contention: ContentionPolicy::Busy,
            retain_lease_across_callbacks: true,
            callbacks: vec![CallbackDecl {
                name: "onShippingAddressChange".into(),
                args: vec![FieldDecl {
                    name: "postalCode".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(32),
                    },
                    optional: false,
                    doc: "Redacted shipping postal code.".into(),
                }],
                result: TypeRef::Int {
                    min: Some(1),
                    max: None,
                },
                budget_ms: 3_000,
                allowed_reentrant_ops: vec![],
            }],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "payments".into(),
            }],
            requires_user_activation: true,
            requires_foreground: true,
            doc: "Present native payment sheet with scoped bidirectional total callbacks.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

fn supported(target: Target, binding: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: true,
        min_os: None,
        refusal_reason: None,
        binding: Some(binding.into()),
        predicates: vec![],
        receipt_class: ReceiptClass::Attended,
    }
}

fn refused(target: Target, reason: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: false,
        min_os: None,
        refusal_reason: Some(reason.into()),
        binding: None,
        predicates: vec![],
        receipt_class: ReceiptClass::Attended,
    }
}

#[derive(Clone, Default)]
pub struct PaymentsReducer;

impl L1Reducer for PaymentsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            ..
        } = input
        {
            if operation == "requestPayment" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!({ "tokenJson": "{\"double\":true}" })),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
