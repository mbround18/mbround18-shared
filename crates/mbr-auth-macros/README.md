# mbr-auth-macros

Attribute macros for the `mbr-auth` family. Use them through the runtime crates:

- `mbr_auth_providers::auth_providers` declares a service's identity providers.
- `mbr_auth_axum::{require_role, require_group, require_any, require_all, require_approval}` guard Axum handlers.

The expanded code refers to those crates by absolute path, so depend on them rather than on this crate. See `docs/guides/auth-providers.md`.
