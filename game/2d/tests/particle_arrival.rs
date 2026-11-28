//! Native late-arrival readback shares its packets with the page check.
#[path = "particle_arrival/mod.rs"]
mod arrival;
mod common;
use common::*;
use exact_game_2d::Sprites;
use exact_game_core::{math::Pose, *};
use exact_game_fx::{Emit, Id, Named};
use exact_gpu_device::{Command, Frame};
fn check(seed: u8, before: bool) -> Check {
    for (target, frame, expected) in arrival::frames(seed, before) {
        let mut device = gpu::open("late particle picture").ok_or("no device")?;
        gpu::submit(&mut device, &target)?;
        let actual = gpu::submit(&mut device, &frame)?.ok_or("no readback")?;
        for (at, (a, b)) in actual.iter().zip(&expected).enumerate() {
            ensure!(
                a.abs_diff(*b) <= 2,
                "particle surface byte {at}: {a} != {b}"
            );
        }
    }
    Ok(())
}
#[test]
fn arrival_alone_draws_the_stationary_particle() {
    check(0, false).unwrap();
}
#[test]
fn pending_picture_reports_and_draws_the_sprite_placeholder() {
    check(0, true).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_permanent_missing_picture_is_refused() {
    refused(check(1, false), "particle surface");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_lost_particle_placeholder_is_refused() {
    refused(check(2, true), "particle surface");
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "arrival alone resolves each pending frame once")]
fn seeded_removed_arrival_wake_is_refused() {
    check(3, false).unwrap();
}
