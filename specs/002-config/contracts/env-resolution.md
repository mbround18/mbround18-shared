# Contract: env / file / base64 resolution

Implemented by `mbr_config::Resolver` and re-exported as free functions in `mbr_config::env`. Adopters (viki, gh-audit, finops, fathom keel) delete their local helpers and call these; the behaviour below is what their existing deployments rely on.

## Signatures

```rust
// mbr_config::env  (ProcessEnv + StdFs)
pub fn secret(name: &str) -> Result<SecretString>;
pub fn secret_opt(name: &str) -> Result<Option<SecretString>>;
pub fn string(name: &str) -> Result<String>;
pub fn string_opt(name: &str) -> Result<Option<String>>;
pub fn parse<T: FromStr>(name: &str) -> Result<T>;
pub fn parse_opt<T: FromStr>(name: &str) -> Result<Option<T>>;

// mbr_config::Resolver  (injectable)
impl<L: Lookup, F: FileReader> Resolver<L, F> {
    pub fn resolve(&self, name: &str) -> Result<Option<(SecretString, Source)>>;
    // + the six methods above with identical semantics
}
```

`name` is used verbatim (no case folding). Callers pass `"DB_PASSWORD"`, never `"DB_PASSWORD_FILE"`.

## Resolution order

| Step | Key consulted | Action | Source |
|---|---|---|---|
| 1 | `NAME` | if set and non-empty → value verbatim | `env` |
| 2 | `NAME_FILE` | if set → `FileReader::read_to_string(path)`; trim one trailing `\n`, then one trailing `\r` | `file` |
| 3 | `NAME_BASE64` | if set → decode with `base64::engine::general_purpose::STANDARD` (padded); must be valid UTF-8; trim as in step 2 | `base64` |
| 4 | — | none set → `None` (`*_opt`) / `ConfigError::Missing { name }` |

The first step whose key is set wins. If more than one key is set, exactly one `tracing::warn!` is emitted per call:
`warn!(name, used = %source, ignored = ?["NAME_FILE", "NAME_BASE64"], "multiple variants set; using {source}")`.

## Errors

| Condition | Error |
|---|---|
| none of the three keys set (non-`_opt`) | `Missing { name }` |
| `NAME_FILE` unreadable, is a directory, not UTF-8 | `Read { name, path, source }` (source kind: `NotFound`, `IsADirectory`, `PermissionDenied`, `InvalidData`) |
| `NAME_FILE` empty after trimming and `allow_empty()` not set | `Read { name, path, source: InvalidData("file is empty") }` |
| `NAME_BASE64` not valid standard base64, or decodes to non-UTF-8 | `Decode { name }` (never includes the text) |
| `parse::<T>` fails | `Invalid { field: name, reason: "not a valid <type_name::<T>()>" }` |
| `NAME` set but empty | treated as unset; falls through to step 2 |

`Display` of every error contains the variable name and (for `Read`) the path, never the value.

## Return types

- `secret*` → `secrecy::SecretString`; `Debug` prints `SecretString([REDACTED])`; use `.expose_secret()` to read.
- `string*` → `String` (for non-secret values such as hostnames); same resolution, same trimming.
- `parse*` → `T: FromStr` from the resolved string.

## Tracing

Every successful resolution emits `debug!(target: "mbr_config::resolve", name, source = %source, "resolved")`. No event, at any level, contains the value, the decoded bytes or the file contents. Tests assert this with a capturing subscriber over the full event text.

## Examples

```rust
use mbr_config::{Resolver, MemFs};
use std::collections::HashMap;

let lookup = HashMap::from([("DB_PASSWORD_FILE".to_string(), "/run/secrets/db".to_string())]);
let fs = MemFs::new().with("/run/secrets/db", "hunter2\n");
let r = Resolver::from_lookup(lookup).with_fs(fs);
assert_eq!(r.secret("DB_PASSWORD")?.expose_secret(), "hunter2");
```

```bash
# all three spellings resolve to the same SecretString
DB_PASSWORD=hunter2
DB_PASSWORD_FILE=/run/secrets/db            # Kubernetes Secret volume mount
DB_PASSWORD_BASE64=aHVudGVyMg==             # legacy pipeline
```
