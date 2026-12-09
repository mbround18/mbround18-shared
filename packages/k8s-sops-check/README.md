# @mbround18/k8s-sops-check

A plaintext guard for Kubernetes trees. It fails when a secret is not SOPS-encrypted to the
agreed age recipients, when a `Secret` manifest carries data, when a kustomization pulls a
remote resource, or when a data-holding kind in a render could be pruned. It decrypts nothing,
needs no key and never prints a value.

## Use

```sh
k8s-sops-check --root k8s $(git ls-files -co --exclude-standard k8s | sed 's#^k8s/##')
k8s-sops-check --render prod target/prod.yaml --no-namespace
```

Exit `0` is clean (one summary line on stdout), `1` means findings (one
`k8s-sops-check: rule N: FILE: MESSAGE` line each on stderr), and `2` is a usage or I/O error.
Flags: `--root DIR`, `--render ENV FILE`, `--no-namespace`, `--protected-kinds K1,K2` and
`--prune-marker KEY`.

## What is here

- `.` (`src/check.js`): `checkFiles` (rules 1 to 6), `DEFAULT_PROTECTED_KINDS`, `DEFAULT_PRUNE_MARKER`.
- `./render` (`src/render.js`): `checkRender` (rules 7 and 8).
- `bin`: `k8s-sops-check` (`src/cli.js`).

Node 24 or later, no runtime dependencies and no build step. The sources are JavaScript with
JSDoc types because Node will not strip types from files under `node_modules`.
[`llms.md`](llms.md) has the API.

## Checks

```sh
pnpm --filter @mbround18/k8s-sops-check test   # Vitest: every rule, the CLI and its exit codes
make k8s-check                                 # both modes on templates/k8s
```

The guide, with the rules table, a CI step and a pre-commit hook, is
[docs/guides/k8s-sops-check.md](../../docs/guides/k8s-sops-check.md).
