### Changed

- `mbr-config` uses `figment` 0.11 (was 0.10). `ConfigError::Parse` holds a `figment::Error` and `LookupEnv` implements `figment::Provider`, so a project that also depends on `figment` directly has to move to 0.11 with it. Three unusual environment values read differently: `[ ]` is now an empty list (it was a list holding one empty string), `{ }` is now an empty table (it was text), and a value that doesn't parse as a list, table or quoted string loses the whitespace around it.
