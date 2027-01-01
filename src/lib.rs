mod compiler;
#[cfg(feature = "portable-replay")]
pub mod portable;
pub mod session;
mod syntax;
mod vm;

use std::fmt;

pub use compiler::{Function, Instruction, Operation, Primitive, Program, compile};
pub use syntax::{Binary, Unary};
pub use vm::{
    CHECKPOINT_INTERVAL, Change, Frame, HistoryInfo, Location, MAX_ARRAY, MAX_CHECKPOINT_BYTES,
    MAX_CHECKPOINTS, MAX_HISTORY, MAX_OBJECTS, Machine, ReplayError, State, Step, Value,
};

pub const MAX_SOURCE: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub message: String,
}

impl Error {
    fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            formatter.write_str(&self.message)
        } else {
            write!(formatter, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod evaluator_tests;
