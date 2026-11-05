# Quickstart: Workspace Foundation

```bash
git clone git@github.com:mbround18/mbround18-shared.git
cd mbround18-shared
make check          # fmt-check + lint + test + deny + llms-check (rustup installs 1.99.1 on first run)
make help           # list targets
make llms           # regenerate llms.txt / llms-full.txt after editing any llms.md
pnpm install && pnpm -r check
docker build -f templates/Dockerfile --build-arg BIN=example-service -t example-service .
docker run --rm example-service   # prints "example-service 0.1.0"
```

Adding a crate:
1. `cargo new --lib crates/mbr-foo`; set `edition.workspace`, `version.workspace`, `license.workspace`, `rust-version.workspace`, `lints.workspace = true`.
2. Write `crates/mbr-foo/llms.md` with the six sections (copy `apps/example-service/llms.md`).
3. `make llms && make check`.
