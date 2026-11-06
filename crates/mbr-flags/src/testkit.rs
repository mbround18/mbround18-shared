//! Conformance check for [`FlagsSource`] adapters.

use crate::{FlagValue, FlagsSource};

/// Assert the source contract for one adapter.
///
/// `load` is repeatable, a change made through `mutate` is seen by the next `load`, and `name`
/// is set. `key` must be addressable by the source (for
/// `EnvSource`, a scalar field of the flags struct).
///
/// # Panics
/// When the source breaks the contract.
#[allow(clippy::expect_used)]
pub async fn assert_source_contract<S: FlagsSource>(
    source: &S,
    key: &str,
    value: FlagValue,
    mutate: impl FnOnce(&str, FlagValue),
) {
    assert!(!source.name().is_empty(), "source name is empty");
    let first = source.load().await.expect("first load");
    let again = source.load().await.expect("second load");
    assert_eq!(first, again, "{}: load is not repeatable", source.name());
    assert_ne!(
        first.get(key),
        Some(&value),
        "{}: {key} already has the probe value",
        source.name()
    );
    mutate(key, value.clone());
    let after = source.load().await.expect("load after mutate");
    assert_eq!(
        after.get(key),
        Some(&value),
        "{}: change to {key} not seen",
        source.name()
    );
}
