# Plan: OIDC endpoints on listed origins

**Spec**: [spec.md](spec.md) | **Status**: Approved

- `OidcConfig::allowed_origins`, its builder method, and `<P>_ALLOWED_ORIGINS`. `finish` validates both.
- `OriginLockedClient::allow_origins` adds to the lock. `new` keeps its signature.
- The list is applied in the client, so token, JWKS, userinfo and discovery requests share one check.
- `OidcConfig` gains a public field, as earlier options did. Code that writes the struct out by hand must add it; the builder and `from_env` are unaffected.
