//! Errors that pick an exit code: 1 for failures, 3 for `--strict` warnings.

/// `--strict` and at least one warning.
#[derive(Debug, thiserror::Error)]
#[error("{count} toolchain warning(s) with --strict")]
pub(crate) struct StrictWarnings {
    pub(crate) count: usize,
}

/// The process exit code for `err`: 3 for `--strict` failures, 1 otherwise. Clap exits 2 on its
/// own for usage errors.
pub(crate) fn exit_code(err: &(dyn std::error::Error + 'static)) -> u8 {
    let strict = err.downcast_ref::<StrictWarnings>().is_some()
        || matches!(
            err.downcast_ref::<mbr_toolchain::Error>(),
            Some(mbr_toolchain::Error::Strict { .. })
        );
    if strict { 3 } else { 1 }
}
