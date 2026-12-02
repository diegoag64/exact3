//! Each frame an integration test validates is held to the check of every draw: the tests
//! here link the library as a product does, where no test of its own compares the two.
use exact_gpu_device::*;

pub type Answer = Result<ResourceChanges, Refusal>;

/// The frame's answer, held to the whole check's.
pub fn validate(frame: &Frame, table: &ResourceTable) -> Answer {
    held(exact_gpu_device::validate(frame, table), frame, table)
}

/// An answer that is the frame's with every draw and every bind checked whole: the same
/// refusal, by its whole text, at the same command, or the same changes and, in development,
/// the same count of entries visited.
pub fn held(answer: Answer, frame: &Frame, table: &ResourceTable) -> Answer {
    assert_eq!(
        answer,
        validate_whole(frame, table),
        "the whole check differs"
    );
    answer
}
