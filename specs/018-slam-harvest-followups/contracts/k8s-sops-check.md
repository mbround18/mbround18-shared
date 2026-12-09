# Contract: @mbround18/k8s-sops-check

## CLI

```text
k8s-sops-check [--root DIR] [--protected-kinds K1,K2] [--prune-marker KEY] FILE...
k8s-sops-check --render ENV FILE [--no-namespace] [--protected-kinds ...] [--prune-marker KEY]
```

- `FILE...` are paths relative to `--root`, typically `git ls-files -co --exclude-standard <dir>`.
- **Exit codes:** `0` means no findings; it prints one summary line to stdout. `1` means findings; each one goes to stderr as `k8s-sops-check: rule N: FILE: MESSAGE`. `2` is a usage or I/O error.
- Nothing is decrypted, no key is needed, and no value is ever printed.

## Rules

| # | Fails when |
|---|---|
| 1 | a file under `secrets/` lacks the `.sops` infix (`*.example` is exempt) |
| 2 | a `.sops` file lacks SOPS metadata or does not parse in its format (dotenv, YAML or JSON) |
| 3 | a non-empty value in a `.sops` file is not `ENC[AES256_GCM,…]` |
| 4 | a file's age recipients differ from those in `<root>/.sops.yaml` |
| 5 | any YAML document is `kind: Secret` with `data` or `stringData` |
| 6 | a kustomization lists a remote resource (`http(s)://`, `git@`, `github.com/`) |
| 7 | in render mode, an object of a protected kind lacks `<prune-marker>: disabled` |
| 8 | in render mode with `--no-namespace`, the render contains a `Namespace` |

## Library

```ts
export function checkFiles(root: string, files: string[], opts?: Partial<CheckOptions>): Finding[];
export function checkRender(env: string, yaml: string, opts?: { forbidNamespace?: boolean } & Partial<CheckOptions>): Finding[];
export const DEFAULT_PROTECTED_KINDS: readonly string[];
export const DEFAULT_PRUNE_MARKER = "kustomize.toolkit.fluxcd.io/prune";
```
