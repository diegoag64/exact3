use super::*;

#[test]
fn multi_watcher_merging_geofence_transitions_and_rearm_work() {
    schema().validate().unwrap();

    let mut loc = LocationSession::default();
    loc.add_watcher(
        1,
        WatchOptions {
            accuracy: Accuracy::Coarse,
            interval_ms: 10_000,
            distance_filter_m: 100,
            background: false,
        },
    )
    .unwrap();
    loc.add_watcher(
        2,
        WatchOptions {
            accuracy: Accuracy::High,
            interval_ms: 1_000,
            distance_filter_m: 10,
            background: true,
        },
    )
    .unwrap();
    let merged = loc.effective_options().unwrap();
    assert_eq!(merged.accuracy, Accuracy::High);
    assert_eq!(merged.interval_ms, 1_000);
    assert_eq!(merged.distance_filter_m, 10);
    assert!(merged.background);

    loc.register_geofence(GeofenceRegion {
        id: "station".into(),
        center: Coordinate {
            latitude: 37.4430,
            longitude: -122.1650,
        },
        radius_m: 150.0,
    })
    .unwrap();
    assert_eq!(loc.rearm_active_regions(), 1);
    assert_eq!(loc.rearm_count(), 1);

    let enter = loc
        .on_fix(
            Coordinate {
                latitude: 37.4431,
                longitude: -122.1650,
            },
            5_000,
        )
        .unwrap();
    assert_eq!(enter.len(), 1);
    assert_eq!(enter[0].transition, GeofenceTransition::Enter);
    assert_eq!(enter[0].timestamp_ms, 5_000);

    let exit = loc
        .on_fix(
            Coordinate {
                latitude: 37.4600,
                longitude: -122.1650,
            },
            9_000,
        )
        .unwrap();
    assert_eq!(exit.len(), 1);
    assert_eq!(exit[0].transition, GeofenceTransition::Exit);
    assert_eq!(loc.delivered().len(), 2);

    loc.destroy();
    assert!(loc.effective_options().is_none());
}

#[test]
fn seeded_refuses_invalid_coordinates_bad_radius_and_post_destroy() {
    let mut loc = LocationSession::default();
    assert_eq!(
        loc.register_geofence(GeofenceRegion {
            id: "bad-lat".into(),
            center: Coordinate {
                latitude: 95.0,
                longitude: 0.0,
            },
            radius_m: 100.0,
        }),
        Err(LocationError::InvalidCoordinate)
    );
    assert_eq!(
        loc.register_geofence(GeofenceRegion {
            id: "tiny".into(),
            center: Coordinate {
                latitude: 37.0,
                longitude: -122.0,
            },
            radius_m: 2.0,
        }),
        Err(LocationError::InvalidRadius)
    );
    loc.destroy();
    assert_eq!(
        loc.on_fix(
            Coordinate {
                latitude: 37.0,
                longitude: -122.0,
            },
            1
        ),
        Err(LocationError::Destroyed)
    );
}
