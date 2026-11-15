use crate::RunnerSubject;
use exact_model::*;
use std::fmt;

/// A transition outside the copied subject's input vocabulary.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CannotTake {
    pub transition: String,
    pub lacks: String,
}

impl fmt::Display for CannotTake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cannot take {}: {}", self.transition, self.lacks)
    }
}

impl std::error::Error for CannotTake {}

impl<S: crate::Subject> RunnerSubject<S> {
    /// Unlike the shared trait, this entry can report an unavailable input.
    /// It leaves the runner, carrier and witness unchanged on that result.
    pub fn try_step(&mut self, command: Command) -> Result<Response, CannotTake> {
        self.can_step(&command)?;
        Ok(self.step(command))
    }
}
