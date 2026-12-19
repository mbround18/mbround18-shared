//! Loading errors, and how framework errors become the port's error codes.

use crate::GenerateError;

/// Why a [`LocalGenerator`](crate::LocalGenerator) could not be built.
///
/// Messages name the missing or broken part, never a path, so they are safe to log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LoadError {
    /// A required part of the model directory is absent (e.g. `"transformer weights"`).
    #[error("the model directory has no {0}")]
    MissingFile(&'static str),
    /// A weights file or config could not be read or does not match the model.
    #[error("the model weights could not be read: {0}")]
    BadWeights(String),
    /// The GPU could not be opened or used.
    #[error("the GPU could not be used: {0}")]
    Device(String),
    /// The cancellation token was cancelled before loading began.
    #[error("cancelled")]
    Cancelled,
    /// A builder setting is unusable; names it (e.g. `"max_frames"`).
    #[error("the setting {0} is not valid")]
    Invalid(&'static str),
}

/// The driver's out-of-memory code as it appears in framework errors.
const CUDA_OOM: &str = "CUDA_ERROR_OUT_OF_MEMORY";

/// Maps a framework error's text to the port's error.
///
/// Out-of-memory keeps its own code; any other driver error means the device cannot be used
/// as it is; anything else is a fault in the run, reported by its first line (framework
/// errors carry shapes, never a description).
#[must_use]
pub fn map_device_error(message: &str) -> GenerateError {
    if message.contains(CUDA_OOM) || message.contains("out of memory") {
        GenerateError::OutOfMemory
    } else if is_device_loss(message) {
        GenerateError::Unreachable
    } else {
        GenerateError::Protocol(crate::redact(
            message.lines().next().unwrap_or_default(),
            &[],
        ))
    }
}

/// The message comes from the GPU driver rather than from the model's maths.
#[must_use]
pub fn is_device_loss(message: &str) -> bool {
    !message.contains(CUDA_OOM)
        && (message.contains("CUDA_ERROR") || message.contains("DriverError"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_memory_keeps_its_code() {
        let e = map_device_error(r#"DriverError(CUDA_ERROR_OUT_OF_MEMORY, "out of memory")"#);
        assert_eq!(e, GenerateError::OutOfMemory);
        assert_eq!(e.code(), "out_of_memory");
    }

    #[test]
    fn other_device_errors_are_unreachable() {
        let e = map_device_error("DriverError(CUDA_ERROR_LAUNCH_FAILED, \"unspecified\")");
        assert_eq!(e.code(), "generator_unreachable");
    }

    #[test]
    fn model_faults_are_protocol_errors() {
        let e = map_device_error("shape mismatch in matmul, lhs: [1, 2], rhs: [3, 4]\nbacktrace");
        assert_eq!(
            e,
            GenerateError::Protocol(
                "shape mismatch in matmul, lhs: [1, 2], rhs: [3, 4]".to_owned()
            )
        );
        assert!(!is_device_loss("CUDA_ERROR_OUT_OF_MEMORY"));
    }

    #[test]
    fn load_errors_name_the_part_not_the_path() {
        let e = LoadError::MissingFile("transformer weights");
        let text = format!("{e} {e:?}");
        assert!(text.contains("transformer weights"));
        assert!(!text.contains('/'));
    }
}
