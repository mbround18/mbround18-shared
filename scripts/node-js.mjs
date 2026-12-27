// Writes the JavaScript that Node loads for our config packages: `lib/*.js` from `src/*.ts`.
// Node won't strip types from files under node_modules, and an install from a git tag runs no
// build, so the output is committed. `--check` fails when it differs from the source (spec 046).
import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import ts from "typescript";

const PACKAGES = ["a11y", "playwright-config", "release-signing", "vite-config", "wasm-loader"];
const check = process.argv.includes("--check");
const root = path.resolve(import.meta.dirname, "../packages");
const stale = [];

const list = (dir) => {
  try {
    return readdirSync(dir);
  } catch (error) {
    if (error.code === "ENOENT") return [];
    throw error;
  }
};

for (const name of PACKAGES) {
  const src = path.join(root, name, "src");
  const lib = path.join(root, name, "lib");
  const wanted = new Map();
  for (const file of readdirSync(src).filter((f) => f.endsWith(".ts") && !f.endsWith(".test.ts"))) {
    const { outputText } = ts.transpileModule(readFileSync(path.join(src, file), "utf8"), {
      fileName: file,
      compilerOptions: {
        target: ts.ScriptTarget.ES2023,
        module: ts.ModuleKind.ESNext,
        verbatimModuleSyntax: true,
        rewriteRelativeImportExtensions: true,
      },
    });
    wanted.set(file.replace(/\.ts$/, ".js"), `// Generated from src/${file} by \`make node-js\`. Do not edit.\n${outputText}`);
  }
  if (!check) mkdirSync(lib, { recursive: true });
  for (const [file, text] of wanted) {
    const target = path.join(lib, file);
    if (list(lib).includes(file) && readFileSync(target, "utf8") === text) continue;
    if (check) stale.push(path.relative(path.dirname(root), target));
    else writeFileSync(target, text);
  }
  for (const file of list(lib).filter((f) => !wanted.has(f))) {
    if (check) stale.push(path.relative(path.dirname(root), path.join(lib, file)));
    else rmSync(path.join(lib, file));
  }
}

if (stale.length > 0) {
  console.error(`Out of date, run \`make node-js\`:\n  ${stale.join("\n  ")}`);
  process.exit(1);
}
