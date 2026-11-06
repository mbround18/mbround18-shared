//! Flags from environment variables: `FLAG_<SCREAMING_SNAKE(name)>`.

use std::sync::Arc;

use mbr_config::{Lookup, ProcessEnv, Resolver};

use super::FlagsSource;
use crate::flags::{FlagKind, field_kinds};
use crate::{FlagValue, Flags, FlagsError, Partial, Result};

/// Reads one variable per scalar flag of `F`. Unset variables contribute nothing; lists and
/// tables are not addressable from env (use a file).
///
/// Values go through `mbr-config`'s [`Resolver`], so `FLAG_X_FILE` and `FLAG_X_BASE64` work too.
#[derive(Clone)]
pub struct EnvSource {
    lookup: Arc<dyn Lookup>,
    prefix: String,
    fields: Vec<(String, FlagKind)>,
}

impl std::fmt::Debug for EnvSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvSource")
            .field("prefix", &self.prefix)
            .field("fields", &self.fields)
            .finish_non_exhaustive()
    }
}

impl EnvSource {
    /// Read `F`'s flags from the process environment.
    #[must_use]
    pub fn for_flags<F: Flags>() -> Self {
        Self::for_flags_with::<F>(ProcessEnv)
    }

    /// Read `F`'s flags through `lookup` (tests pass a `HashMap<String, String>`).
    #[must_use]
    pub fn for_flags_with<F: Flags>(lookup: impl Lookup + 'static) -> Self {
        Self {
            lookup: Arc::new(lookup),
            prefix: "FLAG_".to_owned(),
            fields: field_kinds::<F>()
                .into_iter()
                .filter(|(_, k)| *k != FlagKind::Other)
                .collect(),
        }
    }

    /// Change the variable prefix (default `FLAG_`).
    #[must_use]
    pub fn prefix(mut self, prefix: &str) -> Self {
        prefix.clone_into(&mut self.prefix);
        self
    }

    /// The environment variable for flag `name` under this source's prefix.
    #[must_use]
    pub fn var_for(&self, name: &str) -> String {
        format!("{}{}", self.prefix, name.to_ascii_uppercase())
    }
}

fn parse(kind: FlagKind, raw: &str) -> Result<FlagValue, &'static str> {
    match kind {
        FlagKind::Bool => match raw.to_ascii_lowercase().as_str() {
            "true" | "1" => Ok(FlagValue::Bool(true)),
            "false" | "0" => Ok(FlagValue::Bool(false)),
            _ => Err("expected true, false, 1 or 0"),
        },
        FlagKind::Int => raw
            .parse()
            .map(FlagValue::Int)
            .map_err(|_| "expected an integer"),
        FlagKind::Float => raw
            .parse()
            .map(FlagValue::Float)
            .map_err(|_| "expected a number"),
        FlagKind::Str | FlagKind::Other => Ok(FlagValue::Str(raw.to_owned())),
    }
}

impl FlagsSource for EnvSource {
    fn load(&self) -> impl Future<Output = Result<Partial>> + Send {
        std::future::ready(self.load_now())
    }

    fn name(&self) -> &'static str {
        "env"
    }
}

impl EnvSource {
    fn load_now(&self) -> Result<Partial> {
        let r = Resolver::from_lookup(&*self.lookup);
        let mut out = Partial::new();
        for (name, kind) in &self.fields {
            let var = self.var_for(name);
            let raw = r.string_opt(&var).map_err(|e| FlagsError::Parse {
                source_name: "env",
                key: var.clone(),
                reason: e.to_string(),
            })?;
            if let Some(raw) = raw {
                let v = parse(*kind, &raw).map_err(|reason| FlagsError::Parse {
                    source_name: "env",
                    key: var,
                    reason: reason.to_owned(),
                })?;
                out.insert(name.clone(), v);
            }
        }
        Ok(out)
    }
}
