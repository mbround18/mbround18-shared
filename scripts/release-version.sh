#!/usr/bin/env bash
# Bump the whole repository to a new version: scripts/release-version.sh 0.5.0
#
# - Cargo: the workspace version and every internal entry in [workspace.dependencies]
#   (`cargo set-version`, from cargo-edit), then the lockfile.
# - npm: the `version` of every package.json in packages/ and apps/.
# - Docs: install snippets that name the tag (`tag = "vX.Y.Z"`, `#vX.Y.Z`, `--tag vX.Y.Z`),
#   the mbr-gen template snapshots, and the regenerated llms files.
# - CHANGELOG.md: the entries in changelog.d/ move under `[X.Y.Z] - today`.
#
# It leaves CHANGELOG history, specs/ and the xtask test fixture alone, commits nothing and
# tags nothing: review the diff, land it, then tag the merge commit.
set -euo pipefail

new=${1:-}
if [[ ! $new =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "usage: make release-version V=x.y.z" >&2
  exit 2
fi
cd "$(git rev-parse --show-toplevel)"
old=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
if [[ -z $old ]]; then
  echo "release-version: no [workspace.package] version in Cargo.toml" >&2
  exit 1
fi
if [[ $old == "$new" ]]; then
  echo "release-version: already $new" >&2
  exit 1
fi
if ! cargo set-version --help >/dev/null 2>&1; then
  echo "release-version: needs cargo-edit (cargo install cargo-edit --locked)" >&2
  exit 1
fi
# Stop on a bad changelog entry before changing anything.
cargo run -q -p xtask -- changelog >/dev/null
echo "release-version: $old -> $new"

# Cargo manifests and lockfile.
out=$(cargo set-version --workspace "$new" 2>&1) || { echo "$out" >&2; exit 1; }
out=$(cargo update --workspace 2>&1) || { echo "$out" >&2; exit 1; }

# Paths that keep the old version: history, specs and test fixtures.
keep=(':!CHANGELOG.md' ':!changelog.d' ':!specs' ':!Cargo.lock' ':!pnpm-lock.yaml' ':!apps/xtask/tests/fixture_workspace')
old_re=${old//./\\.}

# npm package versions.
git ls-files 'packages/*/package.json' 'apps/*/package.json' "${keep[@]}" |
  xargs -r sed -i "s/\"version\": \"$old_re\"/\"version\": \"$new\"/"

# Tag references in docs, READMEs and templates, and the version stamped into snapshots.
git grep -lF "v$old" -- . "${keep[@]}" | xargs -r sed -i -E "s/v$old_re\b/v$new/g"
git grep -l "$old_re" -- crates/mbr-gen/tests/snapshots | xargs -r sed -i "s/$old_re/$new/g"

# CHANGELOG: gather the entries under the new version.
cargo run -q -p xtask -- changelog --release "$new" --date "$(date +%F)"

# llms.txt and llms-full.txt carry each crate's version.
cargo run -q -p xtask -- llms

left=$(git grep -n "$old_re" -- . "${keep[@]}" || true)
echo "release-version: done. Review with git diff --stat."
if [[ -n $left ]]; then
  echo "release-version: these still mention $old; check them by hand:"
  echo "$left"
fi
