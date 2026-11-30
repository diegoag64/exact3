use super::*;

#[test]
fn null_string_filtering_and_serialized_geocoding_work() {
    schema().validate().unwrap();
    assert_eq!(clean_place_field(Some("null")), None);
    assert_eq!(clean_place_field(Some("  ")), None);
    assert_eq!(
        clean_place_field(Some("Palo Alto")),
        Some("Palo Alto".into())
    );

    let mut geo = GeocodingSession::default();
    geo.begin_forward(1, "University Ave").unwrap();
    assert!(geo.complete(1));
    geo.begin_reverse(2, 37.44, -122.16).unwrap();
    assert!(geo.complete(2));
    geo.destroy();
}

#[test]
fn seeded_refuses_concurrent_in_flight_empty_query_and_bad_coords() {
    let mut geo = GeocodingSession::default();
    assert_eq!(geo.begin_forward(1, "  "), Err(GeocodingError::EmptyQuery));
    assert_eq!(
        geo.begin_reverse(1, 91.0, 0.0),
        Err(GeocodingError::InvalidCoordinate)
    );
    geo.begin_forward(1, "Station").unwrap();
    assert_eq!(geo.begin_forward(2, "Other"), Err(GeocodingError::Busy));
}
