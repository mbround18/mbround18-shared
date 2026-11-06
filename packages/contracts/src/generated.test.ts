import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, expectTypeOf, it } from "vitest";

import type { Me, Note, PublicFlags } from "./index";
import { CONTRACT_SDL_HASH, MAX_PAGE_SIZE, SESSION_COOKIE_NAME } from "./index";

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : e.name.endsWith(".ts") ? [join(dir, e.name)] : [],
  );
}

const generated = [...files(resolve(import.meta.dirname, "generated-ts")), ...files(resolve(import.meta.dirname, "generated"))];

describe("generated files", () => {
  it("exist", () => {
    const names = generated.map((f) => f.slice(import.meta.dirname.length + 1)).sort();
    expect(names).toEqual(
      expect.arrayContaining([
        "generated-ts/Me.ts",
        "generated-ts/Note.ts",
        "generated-ts/PublicFlags.ts",
        "generated-ts/constants.ts",
        "generated-ts/index.ts",
        "generated/graphql.ts",
        "generated/schema.ts",
      ]),
    );
  });

  it.each(generated)("%s has no bigint", (file) => {
    expect(readFileSync(file, "utf8")).not.toMatch(/\bbigint\b/);
  });

  it.each(generated.filter((f) => f.includes("/generated/")))("%s has no any type", (file) => {
    expect(readFileSync(file, "utf8")).not.toMatch(/:\s*any\b|<any>|\bas any\b/);
  });
});

describe("exports", () => {
  it("carries the Rust constants", () => {
    expect(MAX_PAGE_SIZE).toBe(100);
    expect(SESSION_COOKIE_NAME).toBe("__Host-session");
    expect(CONTRACT_SDL_HASH).toMatch(/^[0-9a-f]{64}$/);
  });

  it("types the REST and GraphQL shapes", () => {
    expectTypeOf<Me>().toEqualTypeOf<{
      userId: string;
      email: string | null;
      displayName: string | null;
      roles: string[];
    }>();
    expectTypeOf<PublicFlags>().toEqualTypeOf<{ new_checkout: boolean }>();
    expectTypeOf<Note["text"]>().toEqualTypeOf<string>();
    expectTypeOf<Note["pinned"]>().toEqualTypeOf<boolean>();
  });
});
