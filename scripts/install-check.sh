#!/usr/bin/env bash
# Installs our config packages from this checkout's HEAD into an empty project, the way a git tag
# is installed, and loads them with plain Node, Playwright and Vite (spec 046). Needs the npm
# registry. Tests what is committed, not the working tree.
set -euo pipefail
repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
sha=$(git -C "$repo" rev-parse HEAD)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"

node - "$repo" "$sha" <<'JS'
const { readFileSync, writeFileSync } = require("node:fs");
const [repo, sha] = process.argv.slice(2);
const names = ["a11y", "api-client", "playwright-config", "release-signing", "vite-config", "wasm-loader"];
const pkg = (n) => JSON.parse(readFileSync(`${repo}/packages/${n}/package.json`, "utf8"));
const dependencies = {};
for (const n of names) {
  dependencies[`@mbround18/${n}`] = `git+file://${repo}#${sha}&path:packages/${n}`;
  Object.assign(dependencies, pkg(n).peerDependencies);
}
dependencies.react = pkg("api-client").devDependencies.react;
dependencies["react-dom"] = dependencies.react;
writeFileSync("package.json", JSON.stringify({ name: "install-check", private: true, type: "module", dependencies }));
JS
printf 'packages: []\n' > pnpm-workspace.yaml
cat > playwright.config.ts <<'TS'
import { definePlaywrightConfig } from "@mbround18/playwright-config";
export default { ...definePlaywrightConfig({ featureAreas: ["smoke"], port: 4173, command: "true" }), reporter: [["list"], ["@mbround18/a11y/reporter"]] };
TS
cat > vite.config.ts <<'TS'
import { defineConfig, mergeConfig } from "vite";
import { offlineShell, vitePreset } from "@mbround18/vite-config";
import { viteWasmAlias } from "@mbround18/wasm-loader/vite";
export default defineConfig(({ command }) =>
  mergeConfig(vitePreset({ apiOrigin: "http://localhost:1", csp: { check: true }, command }), {
    plugins: [offlineShell(), ...viteWasmAlias("@x/wasm", "missing", "main.ts")],
  }),
);
TS
mkdir -p tests/e2e/smoke
cat > tests/e2e/smoke/a.spec.ts <<'TS'
import { test } from "@playwright/test";
import * as a11y from "@mbround18/a11y";
test("loads", () => { if (Object.keys(a11y).length === 0) throw new Error("empty"); });
TS
echo '<!doctype html><script type="module" src="/main.ts"></script>' > index.html
cat > main.ts <<'TS'
import { request } from "@mbround18/api-client";
console.log(request);
TS

pnpm install --no-frozen-lockfile --ignore-scripts
for m in a11y a11y/reporter playwright-config release-signing vite-config wasm-loader wasm-loader/vite; do
  node -e "import('@mbround18/$m')"
done
pnpm exec playwright test --list | tee list.txt
grep -q "Total: 1 test" list.txt
pnpm exec vite build
test -f dist/sw.js
echo "install-check: ok"
