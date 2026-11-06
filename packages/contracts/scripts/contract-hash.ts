// `pnpm run contract-hash`: write src/contract-hash.ts from schema.graphql (run by `make bindings`).
// Node runs this file directly (type stripping), so imports carry their `.ts` extension.
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

import { sdlHash } from "../src/canonical.ts";

const pkg = resolve(import.meta.dirname, "..");
const hash = await sdlHash(readFileSync(resolve(pkg, "schema.graphql"), "utf8"));
writeFileSync(resolve(pkg, "src/contract-hash.ts"), `export const CONTRACT_SDL_HASH = "${hash}";\n`);
console.log(`CONTRACT_SDL_HASH = ${hash}`);
