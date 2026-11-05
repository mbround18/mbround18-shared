//! The key/value seam: process environment in production, a `HashMap` in tests.

use std::collections::HashMap;
use std::sync::Arc;

/// Source of environment-style key/value pairs.
///
/// Implemented by [`ProcessEnv`] (the real environment) and `HashMap<String, String>` (tests),
/// and forwarded through `&L`, `Arc<L>` and `Box<L>`.
pub trait Lookup: Send + Sync {
    /// Value of one key, `None` when unset.
    fn get(&self, key: &str) -> Option<String>;
    /// Every key/value pair; used by the figment env layer to find `PREFIX_*` keys.
    fn vars(&self) -> Vec<(String, String)>;
}

/// [`Lookup`] over the real process environment. Non-UTF-8 keys and values are skipped.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessEnv;

impl Lookup for ProcessEnv {
    fn get(&self, key: &str) -> Option<String> {
        std::env::var_os(key).and_then(|v| v.into_string().ok())
    }

    fn vars(&self) -> Vec<(String, String)> {
        std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect()
    }
}

impl<S: std::hash::BuildHasher + Send + Sync> Lookup for HashMap<String, String, S> {
    fn get(&self, key: &str) -> Option<String> {
        Self::get(self, key).cloned()
    }

    fn vars(&self) -> Vec<(String, String)> {
        self.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }
}

impl<L: Lookup + ?Sized> Lookup for &L {
    fn get(&self, key: &str) -> Option<String> {
        (**self).get(key)
    }

    fn vars(&self) -> Vec<(String, String)> {
        (**self).vars()
    }
}

impl<L: Lookup + ?Sized> Lookup for Arc<L> {
    fn get(&self, key: &str) -> Option<String> {
        (**self).get(key)
    }

    fn vars(&self) -> Vec<(String, String)> {
        (**self).vars()
    }
}

impl<L: Lookup + ?Sized> Lookup for Box<L> {
    fn get(&self, key: &str) -> Option<String> {
        (**self).get(key)
    }

    fn vars(&self) -> Vec<(String, String)> {
        (**self).vars()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_lookup<L: Lookup>(_: &L) {}
    const fn assert_send_sync<T: Send + Sync>() {}

    fn map() -> HashMap<String, String> {
        HashMap::from([
            ("A".to_string(), "1".to_string()),
            ("B".to_string(), "2".to_string()),
        ])
    }

    #[test]
    fn hashmap_get_hit_and_miss() {
        let m = map();
        assert_eq!(Lookup::get(&m, "A"), Some("1".to_string()));
        assert_eq!(Lookup::get(&m, "Z"), None);
    }

    #[test]
    fn hashmap_vars_returns_all_pairs() {
        let mut vars = Lookup::vars(&map());
        vars.sort();
        assert_eq!(
            vars,
            vec![("A".into(), "1".into()), ("B".into(), "2".into())]
        );
    }

    #[test]
    fn forwarding_impls_compile() {
        let m = map();
        assert_lookup(&&m);
        assert_lookup(&Arc::new(m.clone()));
        assert_lookup(&Box::new(m.clone()));
        let dynamic: Box<dyn Lookup> = Box::new(m);
        assert_eq!(dynamic.get("A").as_deref(), Some("1"));
        assert_send_sync::<ProcessEnv>();
    }
}
