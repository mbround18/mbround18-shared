# Data Model: Workspace Foundation

## WorkspaceMember
Derived from `cargo metadata` (Rust) or `packages/*/package.json` (TS).
- `name`: crate or package name (`mbr-*` / `@mbround18/*`)
- `kind`: `Crate | Package`
- `path`: manifest directory
- `publishable`: `publish != false` (crates); `true` for packages with an `llms.md`
- `features`: declared cargo features (crates only), excluding `default`
- `version`: from manifest
- `fragment`: `LlmsFragment` (required when publishable; generator error if missing)

## LlmsFragment
Parsed from `<member>/llms.md`.
- `purpose`: one paragraph (first paragraph under `## Purpose`; the first sentence is used as the one-liner in the index)
- `when_not_to_use`
- `features`: markdown; generator cross-checks that every cargo feature appears in this section (warn, not error)
- `environment`: table or list of env vars read
- `wiring_example`: at least one fenced code block
- `test_adapter`: name of the in-memory/fake adapter
Validation: headings exact and in order; each section non-empty; wiring section contains a code fence.

## LlmsIndex (`llms.txt`)
Rendering rules (stable, deterministic):
```
# mbround18-shared

> Shared Rust crates and TypeScript packages for mbround18 services. Pin git dependencies to a tag.

## Crates
- [mbr-config](crates/mbr-config/llms.md): <first sentence of Purpose>. Features: `a`, `b`.
...
## Packages
- [@mbround18/contracts](packages/contracts/llms.md): ...
## Apps (reference wiring)
- [example-service](apps/example-service/llms.md): ...
## Full reference
- [llms-full.txt](llms-full.txt)
```
Members sorted by name within each group. No timestamps, no versions (versions change per tag and would churn the file).

## llms-full.txt
`# mbround18-shared — full reference` followed by, per member in the same order, `## <name> (<version>)` then the fragment body with headings demoted one level.
