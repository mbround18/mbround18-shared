# Feature Specification: OIDC endpoints on listed origins

**Feature Branch**: `053-oidc-allowed-origins` | **Created**: 2026-12-29 | **Status**: Approved

**Input**: sessionops (`approvals-verifiable-elsewhere`, part 2): the server reaches Keycloak at an internal address while the issuer is public. The origin lock refuses that, so the app turns the lock off. The owner asked for this on 2026-12-29.

## User stories

1. **P1.** I run an app whose server reaches the issuer at an internal address, and people sign in without the origin lock being off.
2. **P1.** An app that lists nothing is locked to the issuer as before.

## Requirements

- **FR-001** `OIDC_ALLOWED_ORIGINS` (any prefix) is a comma-separated list of origins. The builder takes the same list. The default is empty.
- **FR-002** While locked, requests go to the issuer's origin or a listed one. Anything else is refused before connecting.
- **FR-003** An entry is one exact `http` or `https` origin. A wildcard, path, query, fragment, user name or empty entry is a configuration error that names the variable and doesn't quote the entry.
- **FR-004** The token, JWKS and userinfo endpoints may use plain `http` only on a listed origin or loopback. The authorization and logout endpoints, which the browser visits, stay `https` even when listed.
- **FR-005** A discovery document can't add to the list.
- **FR-006** The `iss` check is unchanged.

## Success criteria

- **SC-001** With a public issuer, and token and JWKS on a listed internal origin, sign-in succeeds. On an unlisted origin it is refused without a request being made.
- **SC-002** A token with another `iss` is refused.

## Limits

- The discovery document is still fetched from the issuer. If the server can't reach that address, set the endpoints by hand.
- A discovery document may point at a listed origin, since the operator listed it.
- The separate proposal `oidc-internal-address` (one setting that moves all server-side endpoints) isn't part of this.
