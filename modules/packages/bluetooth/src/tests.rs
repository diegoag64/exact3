use super::*;

#[test]
fn ble_uuid_normalization_scan_filter_mtu_and_lossless_notifications_work() {
    schema().validate().unwrap();
    assert_eq!(
        normalize_gatt_uuid("180D").unwrap(),
        "0000180d-0000-1000-8000-00805f9b34fb"
    );

    let filter = ScanFilter {
        service_uuids: vec!["180d".into()],
        manufacturer_company_id: Some(0x004C),
        name_prefix: Some("Sensor-".into()),
    };
    let adv = BleAdvertisement {
        device_id: "periph-1".into(),
        name: Some("Sensor-HR1".into()),
        service_uuids: vec!["0000180d-0000-1000-8000-00805f9b34fb".into()],
        manufacturer_company_id: Some(0x004C),
        rssi: -52,
    };
    assert!(filter.matches(&adv).unwrap());

    let mut ble = BluetoothSession::default();
    ble.set_restoration_id("exact-ble-restore-1");
    ble.connect("periph-1").unwrap();
    assert_eq!(ble.negotiate_mtu("periph-1", 247).unwrap(), 247);
    let norm = ble.validate_write("periph-1", "2a37", &[0u8; 200]).unwrap();
    assert_eq!(norm, "00002a37-0000-1000-8000-00805f9b34fb");

    ble.push_notification(GattNotification {
        device_id: "periph-1".into(),
        characteristic_uuid: norm,
        value: vec![0x00, 0x48],
    })
    .unwrap();
    assert_eq!(ble.drain_notifications().len(), 1);

    ble.destroy();
    assert_eq!(ble.connected_count(), 0);
}

#[test]
fn seeded_refuses_bad_uuid_mtu_overflow_and_disconnected_write() {
    assert!(matches!(
        normalize_gatt_uuid("not-a-uuid"),
        Err(BluetoothError::InvalidUuid(_))
    ));
    let mut ble = BluetoothSession::default();
    ble.connect("p1").unwrap();
    assert_eq!(
        ble.negotiate_mtu("p1", 1024),
        Err(BluetoothError::InvalidMtu(1024))
    );
    // Default MTU is 23 => max payload 20 bytes; 21 bytes refused.
    assert_eq!(
        ble.validate_write("p1", "2a37", &[0u8; 21]),
        Err(BluetoothError::PayloadExceedsMtu {
            len: 21,
            max_value_len: 20
        })
    );
    assert_eq!(
        ble.validate_write("unknown", "2a37", &[1]),
        Err(BluetoothError::DeviceNotConnected("unknown".into()))
    );
}
