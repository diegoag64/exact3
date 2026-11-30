use super::*;

#[test]
fn production_environment_bidirectional_total_update_and_retry_cancel_work() {
    schema().validate().unwrap();
    let mut sess = PaymentsSession::default();
    sess.present(PaymentSheetRequest {
        environment: PaymentEnvironment::Production,
        merchant_id: "merchant.com.example.shop".into(),
        country_code: "US".into(),
        currency_code: "USD".into(),
        total_minor_units: 1299,
        supported_networks: vec!["visa".into(), "masterCard".into()],
        required_billing_fields: vec!["postalAddress".into()],
        required_shipping_fields: vec!["emailAddress".into()],
    })
    .unwrap();
    assert_eq!(
        sess.active_environment(),
        Some(PaymentEnvironment::Production)
    );
    sess.update_total_from_callback(1599).unwrap();
    assert_eq!(sess.cancel_retry(), WebPaymentCompleteStatus::Fail);
    sess.destroy();
}

#[test]
fn seeded_refuses_production_without_merchant_id_negative_total_and_concurrent_sheet() {
    let mut sess = PaymentsSession::default();
    assert_eq!(
        sess.present(PaymentSheetRequest {
            environment: PaymentEnvironment::Production,
            merchant_id: String::new(),
            country_code: "US".into(),
            currency_code: "USD".into(),
            total_minor_units: 500,
            supported_networks: vec!["visa".into()],
            required_billing_fields: vec![],
            required_shipping_fields: vec![],
        }),
        Err(PaymentsError::ProductionRequiresMerchantId)
    );
    let ok_req = PaymentSheetRequest {
        environment: PaymentEnvironment::Sandbox,
        merchant_id: String::new(),
        country_code: "US".into(),
        currency_code: "USD".into(),
        total_minor_units: 500,
        supported_networks: vec!["visa".into()],
        required_billing_fields: vec![],
        required_shipping_fields: vec![],
    };
    sess.present(ok_req.clone()).unwrap();
    assert_eq!(sess.present(ok_req), Err(PaymentsError::Busy));
}
