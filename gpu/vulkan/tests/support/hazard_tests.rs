//! Handwritten traces for the production access record. The generated sequences check the
//! emitted barriers under synchronization validation; these name the cases a reader found.
use super::*;

const UNIFORM_V: Scope = Scope(Stage::VERTEX_SHADER, Access::UNIFORM_READ);
const UNIFORM_F: Scope = Scope(Stage::FRAGMENT_SHADER, Access::UNIFORM_READ);
const STORAGE_F: Scope = Scope(Stage::FRAGMENT_SHADER, Access::SHADER_STORAGE_READ);
const SAMPLED_V: Scope = Scope(Stage::VERTEX_SHADER, Access::SHADER_SAMPLED_READ);
const SAMPLED_F: Scope = Scope(Stage::FRAGMENT_SHADER, Access::SHADER_SAMPLED_READ);
const READ: Layout = Layout::SHADER_READ_ONLY_OPTIMAL;
const NONE: Layout = Layout::UNDEFINED;

fn written(layout: Layout) -> State {
    let mut state = State::default();
    state.enter(layout, TRANSFER_WRITE, true);
    state
}

#[test]
fn a_stage_and_access_pair_is_covered_only_by_a_barrier_that_reached_it() {
    let mut buffer = written(NONE);
    assert_eq!(
        buffer.enter(NONE, UNIFORM_V, false),
        Some((NONE, TRANSFER_WRITE))
    );
    assert_eq!(
        buffer.enter(NONE, STORAGE_F, false),
        Some((
            NONE,
            Scope(
                Stage::ALL_TRANSFER | Stage::VERTEX_SHADER,
                Access::TRANSFER_WRITE
            )
        ))
    );
    assert!(
        buffer.enter(NONE, UNIFORM_F, false).is_some(),
        "fragment uniform reads were never made visible"
    );
    assert_eq!(buffer.enter(NONE, UNIFORM_F, false), None);
    assert_eq!(buffer.enter(NONE, UNIFORM_V, false), None);
}

#[test]
fn visibility_restarts_at_each_layout_transition() {
    let mut image = written(Layout::TRANSFER_DST_OPTIMAL);
    assert!(image.enter(READ, SAMPLED_V, false).is_some());
    assert!(
        image
            .enter(Layout::TRANSFER_SRC_OPTIMAL, TRANSFER_READ, false)
            .is_some()
    );
    assert!(image.enter(READ, SAMPLED_F, false).is_some());
    assert_eq!(
        image.enter(READ, SAMPLED_V, false),
        Some((
            READ,
            Scope(
                Stage::ALL_TRANSFER | Stage::VERTEX_SHADER | Stage::FRAGMENT_SHADER,
                Access::NONE
            )
        )),
        "the vertex read before the transition does not cover one after it"
    );
}

#[test]
fn a_write_waits_for_the_last_write_and_both_readers() {
    let mut image = written(Layout::TRANSFER_DST_OPTIMAL);
    image.enter(READ, SAMPLED_V, false);
    image.enter(READ, SAMPLED_F, false);
    assert_eq!(
        image.enter(Layout::TRANSFER_DST_OPTIMAL, TRANSFER_WRITE, true),
        Some((
            READ,
            Scope(
                Stage::ALL_TRANSFER | Stage::VERTEX_SHADER | Stage::FRAGMENT_SHADER,
                Access::NONE
            )
        ))
    );
    let mut buffer = written(NONE);
    assert_eq!(
        buffer.enter(NONE, TRANSFER_WRITE, true),
        Some((NONE, TRANSFER_WRITE)),
        "an unread write is made available before the next write"
    );
}

#[test]
fn a_barrier_names_the_write_access_once() {
    let mut image = written(Layout::TRANSFER_DST_OPTIMAL);
    let (_, first) = image
        .enter(Layout::TRANSFER_SRC_OPTIMAL, TRANSFER_READ, false)
        .unwrap();
    let (_, second) = image.enter(READ, SAMPLED_F, false).unwrap();
    assert_eq!((first.1, second.1), (Access::TRANSFER_WRITE, Access::NONE));
}

#[test]
fn compute_stage_hazards_cover_transfer_compute_render_indirect_and_read_buffer() {
    // 1. ALL_TRANSFER -> COMPUTE_SHADER (upload before compute read/write).
    let mut buf = written(NONE);
    assert_eq!(
        buf.enter(NONE, COMPUTE_STORAGE_RW, true),
        Some((NONE, TRANSFER_WRITE))
    );

    // 2. COMPUTE_SHADER -> COMPUTE_SHADER (within-pass consecutive dispatches WAW & RAW).
    assert_eq!(
        buf.enter(
            NONE,
            Scope(Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_READ),
            false
        ),
        Some((NONE, COMPUTE_STORAGE_RW))
    );
    assert_eq!(
        buf.enter(NONE, COMPUTE_STORAGE_RW, true),
        Some((NONE, COMPUTE_STORAGE_RW))
    );

    // 3. COMPUTE_SHADER -> VERTEX_SHADER / FRAGMENT_SHADER / DRAW_INDIRECT.
    assert_eq!(
        buf.enter(NONE, UNIFORM_V, false),
        Some((NONE, COMPUTE_STORAGE_RW))
    );
    assert_eq!(
        buf.enter(NONE, STORAGE_F, false),
        Some((
            NONE,
            Scope(
                Stage::COMPUTE_SHADER | Stage::VERTEX_SHADER,
                COMPUTE_STORAGE_RW.1
            )
        ))
    );
    assert_eq!(
        buf.enter(
            NONE,
            Scope(Stage::DRAW_INDIRECT, Access::INDIRECT_COMMAND_READ),
            false
        ),
        Some((
            NONE,
            Scope(
                Stage::COMPUTE_SHADER | Stage::VERTEX_SHADER | Stage::FRAGMENT_SHADER,
                COMPUTE_STORAGE_RW.1
            )
        ))
    );

    // 4. COMPUTE_SHADER -> ALL_TRANSFER (ReadBuffer copy) -> HOST (staging readback).
    let mut out = State::default();
    assert_eq!(out.enter(NONE, COMPUTE_STORAGE_RW, true), None);
    assert_eq!(
        out.enter(NONE, TRANSFER_READ, false),
        Some((NONE, COMPUTE_STORAGE_RW))
    );
    let mut staging = written(NONE);
    assert_eq!(
        staging.enter(NONE, HOST_READ, false),
        Some((NONE, TRANSFER_WRITE))
    );

    // Storage image transition: TRANSFER_DST -> GENERAL (compute write) -> SHADER_READ_ONLY (fragment).
    let mut img = written(Layout::TRANSFER_DST_OPTIMAL);
    assert_eq!(
        img.enter(Layout::GENERAL, COMPUTE_STORAGE_WRITE, true),
        Some((Layout::TRANSFER_DST_OPTIMAL, TRANSFER_WRITE))
    );
    assert_eq!(
        img.enter(READ, SAMPLED_F, false),
        Some((Layout::GENERAL, COMPUTE_STORAGE_WRITE))
    );
}
