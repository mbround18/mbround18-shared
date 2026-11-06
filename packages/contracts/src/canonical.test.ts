import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

import { canonicalSdl, sdlHash } from "./canonical";
import { CONTRACT_SDL_HASH } from "./contract-hash";

const root = resolve(import.meta.dirname, "../../..");
const kit = resolve(root, "crates/mbr-contract-kit/tests/fixtures/contract-hash");
const read = (path: string): string => readFileSync(path, "utf8");

// Golden files written by the Rust implementation (`mbr_contract_kit::canonical_sdl` + sha256sum).
const GOLDEN = ["basic", "reordered", "described", "extended", "values"] as const;
// 010's frozen fixture hash (crates/mbr-graphql-axum/tests/build_hash.rs `BASE_HASH`).
const BASE_HASH = "154a683f66177cb5b25ec85dd1d9142bf7d5aac6b61677b3d23eab61f5aacf9b";

describe("canonicalSdl", () => {
  it.each(GOLDEN)("%s matches the Rust canonical text and hash", async (name) => {
    const sdl = read(resolve(kit, `${name}.graphql`));
    expect(canonicalSdl(sdl)).toBe(read(resolve(kit, `${name}.canonical.txt`)));
    expect(await sdlHash(sdl)).toBe(read(resolve(kit, `${name}.sha256`)).trim());
  });

  it("ignores order, descriptions, directives and extensions", async () => {
    const hashes = await Promise.all(
      ["basic", "reordered", "described", "extended"].map((n) => sdlHash(read(resolve(kit, `${n}.graphql`)))),
    );
    expect(new Set(hashes).size).toBe(1);
  });

  it("hashes CRLF input like LF", async () => {
    const sdl = read(resolve(kit, "basic.graphql"));
    expect(await sdlHash(sdl.replaceAll("\n", "\r\n"))).toBe(await sdlHash(sdl));
  });

  it("changes when a field is renamed", async () => {
    const sdl = read(resolve(kit, "basic.graphql"));
    expect(await sdlHash(sdl.replace("title", "heading"))).not.toBe(await sdlHash(sdl));
  });

  it("matches 010's frozen fixture hash", async () => {
    const sdl = read(resolve(root, "crates/mbr-graphql-axum/tests/fixtures/base.graphql"));
    expect(await sdlHash(sdl)).toBe(BASE_HASH);
  });

  it("rejects invalid SDL", () => {
    expect(() => canonicalSdl("type {")).toThrow();
  });
});

describe("CONTRACT_SDL_HASH", () => {
  it("is the hash of the committed schema.graphql", async () => {
    expect(CONTRACT_SDL_HASH).toMatch(/^[0-9a-f]{64}$/);
    expect(await sdlHash(read(resolve(import.meta.dirname, "../schema.graphql")))).toBe(CONTRACT_SDL_HASH);
  });
});
