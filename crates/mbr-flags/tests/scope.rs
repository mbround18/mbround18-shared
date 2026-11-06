//! Per-scope overrides.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;

use mbr_flags::{FlagStore, MemSource, NoOverrides, Partial, ScopeOverrides};
use support::TestFlags;

struct HouseholdId(&'static str);

struct HouseholdOverrides;

impl ScopeOverrides<TestFlags, HouseholdId> for HouseholdOverrides {
    fn overrides(&self, scope: &HouseholdId) -> Option<Partial> {
        (scope.0 == "h-1").then(|| [("new_checkout".to_owned(), false.into())].into())
    }
}

#[tokio::test]
async fn scope_overrides_merge_without_touching_global() {
    let mem = MemSource::new();
    mem.set("new_checkout", true);
    let store = FlagStore::<TestFlags>::builder()
        .source(mem)
        .scope_overrides(HouseholdOverrides)
        .finish()
        .await
        .unwrap();
    let global = store.snapshot();
    assert!(!store.for_scope(&HouseholdId("h-1")).unwrap().new_checkout);
    let h2 = store.for_scope(&HouseholdId("h-2")).unwrap();
    assert!(h2.new_checkout);
    assert!(
        Arc::ptr_eq(&h2, &global),
        "no override: the global snapshot itself"
    );
    assert!(Arc::ptr_eq(&store.snapshot(), &global));
}

#[tokio::test]
async fn no_overrides_returns_global() {
    let store = FlagStore::<TestFlags>::builder()
        .scope_overrides::<&str>(NoOverrides)
        .finish()
        .await
        .unwrap();
    assert!(Arc::ptr_eq(
        &store.for_scope(&"anyone").unwrap(),
        &store.snapshot()
    ));
    // A scope type with nothing registered also falls back to global.
    assert!(Arc::ptr_eq(
        &store.for_scope(&42_u32).unwrap(),
        &store.snapshot()
    ));
}
