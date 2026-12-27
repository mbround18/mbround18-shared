//! Layered loader: defaults < TOML file < `PREFIX_SECTION__KEY` env < CLI overlay, then `validate()`.

use std::path::{Path, PathBuf};

use figment::providers::{Format as _, Serialized, Toml};
use figment::value::{Dict, Map, Value};
use figment::{Figment, Metadata, Profile, Provider};
use serde::{Deserialize, Serialize};

use crate::{ConfigError, Lookup, ProcessEnv, Result, Validate};

/// Builder for a layered configuration load. See `specs/002-config/contracts/loader.md`.
///
/// ```no_run
/// # use mbr_config::{Loader, Validate, ConfigError};
/// # #[derive(Default, serde::Deserialize, serde::Serialize)] struct Settings { name: String }
/// # mbr_config::no_validate!(Settings);
/// # #[derive(serde::Serialize)] struct Cli { name: Option<String> }
/// # let cli = Cli { name: None };
/// let settings: Settings = Loader::new("APP")
///     .file_opt("config.toml")   // or .file("config.toml") to require it
///     .env()                     // APP_* and APP_CONFIG
///     .cli(&cli)                 // clap struct implementing Serialize
///     .load()?;
/// # Ok::<(), ConfigError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Loader<L: Lookup = ProcessEnv> {
    prefix: String,
    lookup: L,
    file: Option<(PathBuf, bool)>,
    env: bool,
    env_ignore: Vec<String>,
    cli: Option<Value>,
}

impl Loader<ProcessEnv> {
    /// Start a loader over the process environment. `prefix` is normalised to upper case with
    /// exactly one trailing underscore (`"app"`, `"APP_"`, `"app__"` → `"APP_"`).
    ///
    /// With feature `dotenv`, the first call loads `.env` from the working directory once.
    #[must_use]
    pub fn new(prefix: &str) -> Self {
        #[cfg(feature = "dotenv")]
        {
            static DOTENV: std::sync::Once = std::sync::Once::new();
            DOTENV.call_once(|| {
                dotenvy::dotenv().ok();
            });
        }
        Self {
            prefix: normalise_prefix(prefix),
            lookup: ProcessEnv,
            file: None,
            env: false,
            env_ignore: Vec::new(),
            cli: None,
        }
    }
}

impl<L: Lookup> Loader<L> {
    /// Swap the key/value source (tests inject a `HashMap`).
    pub fn lookup<L2: Lookup>(self, lookup: L2) -> Loader<L2> {
        Loader {
            prefix: self.prefix,
            lookup,
            file: self.file,
            env: self.env,
            env_ignore: self.env_ignore,
            cli: self.cli,
        }
    }

    /// Require a TOML file; a missing file is a `Parse` error naming the path.
    #[must_use]
    pub fn file(mut self, path: impl AsRef<Path>) -> Self {
        self.file = Some((path.as_ref().to_path_buf(), true));
        self
    }

    /// Read a TOML file if it exists.
    #[must_use]
    pub fn file_opt(mut self, path: impl AsRef<Path>) -> Self {
        self.file = Some((path.as_ref().to_path_buf(), false));
        self
    }

    /// Enable the `PREFIX_SECTION__KEY` layer and, when no `file*()` was given, read
    /// `<PREFIX>CONFIG` as a TOML path (unset: skipped; set but missing: `Parse`).
    #[must_use]
    pub const fn env(mut self) -> Self {
        self.env = true;
        self
    }

    /// Prefixed keys the env layer must not map onto settings, named without the prefix
    /// (`"LOG"` skips `APP_LOG`). Use it for variables another crate reads under the same prefix,
    /// such as `mbr_telemetry::env::PREFIXED_KEYS`; `deny_unknown_fields` would otherwise reject
    /// them. Matching is case-insensitive on the upper-cased key.
    #[must_use]
    pub fn env_ignore<I, S>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.env_ignore
            .extend(keys.into_iter().map(|k| k.as_ref().to_ascii_uppercase()));
        self
    }

    /// Overlay the `Some` fields of a serialisable CLI struct as the highest-precedence layer.
    /// `None` leaves and empty sections are pruned so they never clear lower layers.
    #[must_use]
    pub fn cli<A: Serialize>(mut self, args: &A) -> Self {
        self.cli = Value::serialize(args).ok().and_then(prune);
        self
    }

    /// The normalised prefix, e.g. `"APP_"`.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Merge every layer, extract `T` and run [`Validate::validate`].
    ///
    /// # Errors
    /// `Parse` for a missing required file, unknown key or type mismatch; the `Invalid` error
    /// returned by `validate()` verbatim.
    pub fn load<T>(self) -> Result<T>
    where
        T: for<'de> Deserialize<'de> + Serialize + Default + Validate,
    {
        let mut figment = Figment::from(Serialized::defaults(T::default()));

        let file = self.file.clone().or_else(|| {
            self.env
                .then(|| self.lookup.get(&format!("{}CONFIG", self.prefix)))
                .flatten()
                // The operator named the file, so it must exist: silently running on defaults
                // because of a typo in `APP_CONFIG` is worse than failing to start.
                .map(|p| (PathBuf::from(p), true))
        });
        if let Some((path, required)) = file {
            if path.is_file() {
                figment = figment.merge(Toml::file(&path).search(false).required(true));
            } else if required {
                return Err(ConfigError::Parse {
                    source: Box::new(figment::Error::from(format!(
                        "configuration file {} not found",
                        path.display()
                    ))),
                });
            } else {
                tracing::debug!(path = %path.display(), "optional configuration file not found; skipped");
            }
        }
        if self.env {
            figment = figment.merge(LookupEnv {
                prefix: self.prefix.clone(),
                lookup: &self.lookup,
                ignore: self.env_ignore.clone(),
            });
        }
        if let Some(cli) = self.cli {
            figment = figment.merge(Serialized::defaults(cli));
        }

        let value: T = figment.extract().map_err(|source| ConfigError::Parse {
            source: Box::new(source),
        })?;
        value.validate()?;
        Ok(value)
    }
}

fn normalise_prefix(prefix: &str) -> String {
    let mut p = prefix.trim_end_matches('_').to_ascii_uppercase();
    p.push('_');
    p
}

/// Drop `Empty` leaves and dicts that become empty, recursively.
fn prune(value: Value) -> Option<Value> {
    match value {
        Value::Empty(..) => None,
        Value::Dict(tag, dict) => {
            let pruned: Dict = dict
                .into_iter()
                .filter_map(|(k, v)| prune(v).map(|v| (k, v)))
                .collect();
            (!pruned.is_empty()).then_some(Value::Dict(tag, pruned))
        }
        other => Some(other),
    }
}

/// figment [`Provider`] over a [`Lookup`]: keeps `PREFIX_*` keys, strips the prefix, lowercases,
/// and splits on `__` into nested sections (`APP_LISTEN__PORT=9001` → `listen.port = 9001`).
///
/// Public so adopters can reuse it inside a custom `Figment`.
#[derive(Debug, Clone)]
pub struct LookupEnv<L: Lookup> {
    /// Normalised prefix including the trailing underscore.
    pub prefix: String,
    /// The key/value source.
    pub lookup: L,
    /// Upper-cased keys (without the prefix) to leave out; see [`Loader::env_ignore`].
    pub ignore: Vec<String>,
}

impl<L: Lookup> LookupEnv<L> {
    /// Build the provider; `prefix` is normalised like [`Loader::new`].
    pub fn new(prefix: &str, lookup: L) -> Self {
        Self {
            prefix: normalise_prefix(prefix),
            lookup,
            ignore: Vec::new(),
        }
    }
}

impl<L: Lookup> Provider for LookupEnv<L> {
    fn metadata(&self) -> Metadata {
        Metadata::named(format!("env ({}*)", self.prefix))
    }

    fn data(&self) -> figment::Result<Map<Profile, Dict>> {
        let mut root = Dict::new();
        for (key, value) in self.lookup.vars() {
            let Some(rest) = key.strip_prefix(&self.prefix) else {
                continue;
            };
            if rest.is_empty() || rest == "CONFIG" || self.ignore.iter().any(|k| k == rest) {
                continue;
            }
            let path: Vec<String> = rest.split("__").map(str::to_ascii_lowercase).collect();
            let parsed: Value = value.parse().unwrap_or_else(|_| Value::from(value.clone()));
            insert(&mut root, &path, parsed);
        }
        Ok(Profile::Default.collect(root))
    }
}

fn insert(dict: &mut Dict, path: &[String], value: Value) {
    let Some((head, tail)) = path.split_first() else {
        return;
    };
    if tail.is_empty() {
        dict.insert(head.clone(), value);
        return;
    }
    let child = dict
        .entry(head.clone())
        .or_insert_with(|| Value::Dict(figment::value::Tag::Default, Dict::new()));
    if !matches!(child, Value::Dict(..)) {
        *child = Value::Dict(figment::value::Tag::Default, Dict::new());
    }
    if let Value::Dict(_, inner) = child {
        insert(inner, tail, value);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn provider(prefix: &str, pairs: &[(&str, &str)]) -> LookupEnv<HashMap<String, String>> {
        let map = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        LookupEnv::new(prefix, map)
    }

    fn get<'a>(dict: &'a Dict, path: &[&str]) -> Option<&'a Value> {
        let (head, tail) = path.split_first()?;
        let v = dict.get(head)?;
        if tail.is_empty() {
            return Some(v);
        }
        match v {
            Value::Dict(_, inner) => get(inner, tail),
            _ => None,
        }
    }

    fn data(p: &LookupEnv<HashMap<String, String>>) -> Dict {
        p.data().unwrap().remove(&Profile::Default).unwrap()
    }

    #[test]
    fn ignored_keys_are_skipped() {
        let mut p = provider(
            "APP",
            &[
                ("APP_LOG", "debug"),
                ("APP_LOG_FORMAT", "json"),
                ("APP_LOGGING", "x"),
            ],
        );
        p.ignore = vec!["LOG".into(), "LOG_FORMAT".into()];
        let d = data(&p);
        assert!(get(&d, &["log"]).is_none());
        assert!(get(&d, &["log_format"]).is_none());
        assert!(
            get(&d, &["logging"]).is_some(),
            "only exact keys are ignored"
        );
    }

    #[test]
    fn nested_key_is_coerced_to_integer() {
        let d = data(&provider("APP", &[("APP_DATABASE__MAX_CONNECTIONS", "5")]));
        let v = get(&d, &["database", "max_connections"]).unwrap();
        assert_eq!(v.to_num().unwrap().to_u128(), Some(5), "{v:?}");
    }

    #[test]
    fn other_prefixes_and_bare_keys_are_ignored() {
        let d = data(&provider(
            "OTHER",
            &[("APP_X", "1"), ("X", "2"), ("OTHER_CONFIG", "/c")],
        ));
        assert!(d.is_empty(), "{d:?}");
    }

    #[test]
    fn three_levels_nest() {
        let d = data(&provider("APP", &[("APP_A__B__C", "true")]));
        assert_eq!(get(&d, &["a", "b", "c"]).unwrap().to_bool(), Some(true));
    }

    #[test]
    fn prune_removes_none_and_empty_dicts() {
        #[derive(Serialize)]
        struct Cli {
            listen: Listen,
            name: Option<String>,
            empty: Empty,
        }
        #[derive(Serialize)]
        struct Listen {
            port: Option<u16>,
            host: Option<String>,
        }
        #[derive(Serialize)]
        struct Empty {
            x: Option<u8>,
        }
        let v = prune(
            Value::serialize(Cli {
                listen: Listen {
                    port: Some(9),
                    host: None,
                },
                name: None,
                empty: Empty { x: None },
            })
            .unwrap(),
        )
        .unwrap();
        let Value::Dict(_, d) = v else { panic!() };
        assert_eq!(d.len(), 1);
        assert_eq!(
            get(&d, &["listen", "port"])
                .unwrap()
                .to_num()
                .unwrap()
                .to_u128(),
            Some(9)
        );
        assert!(get(&d, &["listen", "host"]).is_none());
    }
}
