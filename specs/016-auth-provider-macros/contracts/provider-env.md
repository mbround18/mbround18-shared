# Contract: Provider environment variables

`<P>` is the provider id uppercased, with `-` replaced by `_`. Every secret also accepts `<VAR>_FILE`.

## Common

| Variable | Default | Notes |
|---|---|---|
| `<P>_ENABLED` | `true` | `false` skips the provider entirely; its other vars are not checked. |
| `<P>_REDIRECT_URL` | `<origin>/auth/<id>/callback` (more than one provider) or `<origin>/auth/callback` (exactly one) | |

## oidc (preset keycloak | generic) and google

| Variable | Required | Notes |
|---|---|---|
| `<P>_ISSUER` (alias `<P>_ISSUER_URL`) | yes (google: no, fixed to `https://accounts.google.com`) | Discovery runs at load time. |
| `<P>_CLIENT_ID` | yes | |
| `<P>_CLIENT_SECRET` | keycloak/generic: no (public client + PKCE); google: yes | |
| `<P>_SCOPES` | no | |
| `<P>_CLAIMS_PRESET` | no | Overrides the declared preset. |
| `<P>_ALLOWED_DOMAINS` | no | google only: comma-separated `hd` allow-list. |
| `<P>_MEMBERSHIP_CLIENTS` | no | Client-role filter (empty means all). |
| Other existing `mbr-auth-oidc` vars | no | Unchanged from 006 (`_CA_FILE`, `_ROLES_CLAIM`, `_SILENT_REAUTH`, ...). |

## github

`<P>_CLIENT_ID` and `<P>_CLIENT_SECRET` are required. Optional: `<P>_ALLOWED_ORGS`, `<P>_MAP_ORGS` (bool), `<P>_MEMBERSHIP_ORGS`.

## discord

`<P>_CLIENT_ID` and `<P>_CLIENT_SECRET` are required. Optional: `<P>_REQUIRED_GUILD`, `<P>_MAP_GUILDS` (comma-separated guild ids).

## passkeys

Configured through the existing `PasskeyConfig` (`PASSKEY_RP_ID`, `PASSKEY_RP_NAME`, `PASSKEY_ORIGINS`), read only when `passkeys` is declared.

## Errors

The loader validates every enabled provider before returning. Output example:

```text
auth provider configuration is invalid (3 problems):
  KEYCLOAK_CLIENT_ID: missing
  GITHUB_CLIENT_SECRET: missing (or GITHUB_CLIENT_SECRET_FILE)
  GOOGLE_ALLOWED_DOMAINS: entry 2 is empty
```

No value is ever printed. If every declared provider is disabled, the error is `no auth provider is enabled; set at least one <ID>_ENABLED=true`.
