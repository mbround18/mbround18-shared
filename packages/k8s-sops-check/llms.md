## Purpose
A plaintext guard for a Kubernetes tree, as a CLI (`k8s-sops-check`) and a library. `checkFiles(root, files, opts?)` runs rules 1–6 over paths relative to `root` (missing paths are skipped): (1) a file under a `secrets/` directory lacks the `.sops` infix; (2) a `.sops` file lacks SOPS metadata (version, MAC, age recipients) or does not parse as dotenv (`.env`), JSON (`.json`) or the SOPS binary envelope (anything else); (3) a non-empty value or dotenv comment in it is not `ENC[AES256_GCM,…]`; (4) its age recipients differ from those in `<root>/.sops.yaml` (or that file is missing); (5) any YAML document is `kind: Secret` with `data:` or `stringData:`; (6) a kustomization lists a remote `resources`/`components`/`bases`/`crds` entry (`http(s)://`, `git@`, `github.com/`). A file ending in `.example` is exempt from rules 1–3 but still checked by rule 5. `checkRender(env, yaml, opts?)` (`./render`) runs rules 7–8 on a `kustomize build` output: (7) every object of a protected kind, and any `Namespace`, carries `<pruneMarker>: disabled` under `metadata.annotations`; (8) with `forbidNamespace`, the render holds no `Namespace`. Findings are `{ rule, file, message }`; `file` is the environment in render mode; messages name keys, kinds and object ids, never values. Nothing is decrypted and no key is needed.

## When not to use
- Not a validator of ciphertext: it checks SOPS shapes and metadata, not that a file decrypts or that the MAC verifies. Run `sops --decrypt` in a keyed job for that.
- Not a schema validator; use kubeconform on the render.
- Do not feed it a decrypted working copy you keep out of git; list files with `git ls-files -co --exclude-standard` so ignored files are skipped.
- The YAML reading is line-based (top-level keys, two-space `metadata`, four-space annotations, as `kustomize build` emits); it is not a general YAML parser. Run render mode on kustomize output, not on hand-written YAML with flow mappings.

## Features
No build-time features, no runtime dependencies, Node ≥24. Plain ESM JavaScript with JSDoc types (Node will not strip TypeScript types under `node_modules`).
- `.`: `checkFiles(root: string, files: string[], opts?: Partial<CheckOptions>): Finding[]`, `formatOf(path)`, `recipientsOf(root): Set<string> | null`, `DEFAULT_PROTECTED_KINDS` (`postgresql.cnpg.io/Cluster`, `postgresql.cnpg.io/Database`, `apps/StatefulSet`, `/PersistentVolumeClaim`), `DEFAULT_PRUNE_MARKER` (`kustomize.toolkit.fluxcd.io/prune`), `IN_SECRETS`, types `Finding`, `CheckOptions` (`{ root, recipients: Set<string> | null, protectedKinds: Set<string>, pruneMarker }`; `recipients` given explicitly replaces `.sops.yaml`).
- `./render`: `checkRender(env: string, yaml: string, opts?: Partial<CheckOptions> & { forbidNamespace?: boolean }): Finding[]`, `renderedObjects(yaml)`.
- `bin` `k8s-sops-check`: `[--root DIR] [--protected-kinds K1,K2] [--prune-marker KEY] FILE...` or `--render ENV FILE [--no-namespace] [--protected-kinds ...] [--prune-marker KEY]`. Kinds are `group/Kind`; a bare `Kind` is the core group. Exit 0 with `k8s-sops-check: ok (N files, M encrypted)` on stdout; exit 1 with `k8s-sops-check: rule N: FILE: MESSAGE` per finding on stderr; exit 2 on a usage or I/O error.

## Environment
None. The recipients come from `<root>/.sops.yaml` (every `age1…` key outside comments).

## Wiring example
```json
"devDependencies": {
  "@mbround18/k8s-sops-check": "github:mbround18/mbround18-shared#<tag>&path:packages/k8s-sops-check"
}
```

```sh
pnpm exec k8s-sops-check --root k8s $(git ls-files -co --exclude-standard k8s | sed 's#^k8s/##')
kustomize build k8s/overlays/prod > target/prod.yaml
pnpm exec k8s-sops-check --render prod target/prod.yaml --no-namespace
```

```js
import { checkFiles } from "@mbround18/k8s-sops-check";
const findings = checkFiles("k8s", ["dev/secrets/app.sops.env"]);
```

## Test adapter
Vitest (`src/*.test.ts`). Fixture trees are written to a temp dir per test (`src/test-fixtures.ts`: synthetic ciphertext and dummy age recipients that no key matches), and the marker `PLANTED-7f3a` is planted in each; the tests assert it never appears in a finding, stdout or stderr. `cli.test.ts` spawns `node src/cli.js`, and also runs a copy of the package from under a temp `node_modules/`.
