# Guarding a Kubernetes tree against plaintext secrets

`@mbround18/k8s-sops-check` checks a directory of Kubernetes manifests and kustomize overlays
before anything is committed or applied. Secrets must be SOPS-encrypted to the agreed age
recipients, no `Secret` manifest may carry data, kustomizations may not pull remote resources,
and kinds that hold data (databases, StatefulSets, volumes) keep pruning switched off.

It reads ciphertext shapes and metadata only. It decrypts nothing, needs no key, and prints file
names, rule numbers and key names, never a value.

The package's [`llms.md`](../../packages/k8s-sops-check/llms.md) has the API.

## Installing it

Add it as a dev dependency by git path, like the other shared TS packages:

```json
"devDependencies": {
  "@mbround18/k8s-sops-check": "github:mbround18/mbround18-shared#<tag>&path:packages/k8s-sops-check"
}
```

It needs Node 24 or later and has no runtime dependencies. There is no build step: the sources
are plain JavaScript with JSDoc types, so the bin runs straight from `node_modules`.

## Running it

Pass the files git knows about, relative to the tree's root:

```sh
pnpm exec k8s-sops-check --root k8s $(git ls-files -co --exclude-standard k8s | sed 's#^k8s/##')
```

`git ls-files -co --exclude-standard` lists tracked and untracked files but skips ignored ones,
so a decrypted working copy you keep out of git is never checked (and never flagged).

To check a rendered environment (rules 7 and 8), render it first and point the check at the file:

```sh
kustomize build k8s/overlays/prod > target/prod.yaml
pnpm exec k8s-sops-check --render prod target/prod.yaml --no-namespace
```

Use `--no-namespace` when the environment does not own its namespace (another repo creates it):
any `Namespace` in the render then fails rule 8.

| Exit | Meaning | Output |
|---|---|---|
| `0` | no findings | one summary line on stdout, such as `k8s-sops-check: ok (12 files, 3 encrypted)` |
| `1` | findings | one line per finding on stderr: `k8s-sops-check: rule N: FILE: MESSAGE` |
| `2` | usage or I/O error | one line on stderr |

## The rules

| # | Fails when |
|---|---|
| 1 | a file under a `secrets/` directory lacks the `.sops` infix (`app.sops.env`, `app.sops.json`, `app.sops`) |
| 2 | a `.sops` file lacks SOPS metadata (version, MAC, age recipients) or does not parse in its format: dotenv for `.env`, JSON for `.json`, the SOPS binary envelope otherwise |
| 3 | a non-empty value (or a dotenv comment) in a `.sops` file is not `ENC[AES256_GCM,…]` |
| 4 | a `.sops` file's age recipients differ from the set in `<root>/.sops.yaml`, or there is no such file |
| 5 | any YAML document is `kind: Secret` with `data:` or `stringData:`; use a `secretGenerator` on a `.sops` file instead |
| 6 | a kustomization lists a remote resource, component, base or CRD (`http(s)://`, `git@`, `github.com/`) |
| 7 | in render mode, an object of a protected kind, or a `Namespace`, lacks `<prune-marker>: disabled` |
| 8 | in render mode with `--no-namespace`, the render contains a `Namespace` |

A file ending in `.example` is a template. It is exempt from rules 1 to 3, so a placeholder
file such as `secrets/app.sops.env.example` can sit beside the real one. It is still checked by
rule 5: a `Secret` manifest with data is never acceptable, not even as an example.

## Configuring render mode

Rule 7 protects these kinds by default, written `group/Kind` (the core group is empty):
`postgresql.cnpg.io/Cluster`, `postgresql.cnpg.io/Database`, `apps/StatefulSet` and
`/PersistentVolumeClaim`. The default marker is `kustomize.toolkit.fluxcd.io/prune`.

```sh
k8s-sops-check --render prod target/prod.yaml \
  --protected-kinds apps/StatefulSet,PersistentVolumeClaim,mongodbcommunity.mongodb.com/MongoDBCommunity \
  --prune-marker kustomize.toolkit.fluxcd.io/prune
```

`--protected-kinds` replaces the default set. A bare `Kind` means the core group.

## In CI

Run it as a step before rendering or applying:

```yaml
- uses: actions/setup-node@v4
  with: { node-version: 24 }
- run: pnpm install --frozen-lockfile
- run: pnpm exec k8s-sops-check --root k8s $(git ls-files -co --exclude-standard k8s | sed 's#^k8s/##')
- run: kustomize build k8s/overlays/prod > prod.yaml && pnpm exec k8s-sops-check --render prod prod.yaml
```

In this repository, `make k8s-check` runs both modes on `templates/k8s`.

## As a pre-commit hook

With [pre-commit](https://pre-commit.com), a local hook keeps plaintext out of every commit:

```yaml
# .pre-commit-config.yaml
repos:
  - repo: local
    hooks:
      - id: k8s-sops-check
        name: k8s-sops-check
        language: system
        entry: sh -c 'pnpm exec k8s-sops-check --root k8s $(git ls-files -co --exclude-standard k8s | sed "s#^k8s/##")'
        pass_filenames: false
        files: ^k8s/
```

`pass_filenames: false` makes it check the whole tree, so a recipient change in `.sops.yaml` is
checked against every encrypted file, not only the ones staged.

## Using it as a library

```js
import { checkFiles } from "@mbround18/k8s-sops-check";
import { checkRender } from "@mbround18/k8s-sops-check/render";

const findings = checkFiles("k8s", ["dev/secrets/app.sops.env", "dev/kustomization.yaml"]);
const rendered = checkRender("prod", yamlText, { forbidNamespace: true });
```

Each `Finding` is `{ rule, file, message }`.
