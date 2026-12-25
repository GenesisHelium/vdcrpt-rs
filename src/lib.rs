//! Core library for vdcrpt, a video corruptor.
//!
//! Video data is converted to raw AVI through FFmpeg, the binary data is
//! mutated in place, and the result is re-encoded through FFmpeg.

mod effects;
mod video;

pub use effects::repeat;
pub use video::Video;

use std::fmt;

/// Errors produced while loading, corrupting, or saving a video.
#[derive(Debug, Clone)]
pub enum Error {
    /// A filesystem operation failed.
    Io(String),
    /// FFmpeg could not be started or did not behave as expected.
    FfmpegOperation(String),
    /// FFmpeg ran but exited with an error.
    FfmpegProcess(String),
    /// The corruption parameters cannot be applied to this video.
    InvalidInput(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message)
            | Self::FfmpegOperation(message)
            | Self::FfmpegProcess(message)
            | Self::InvalidInput(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
