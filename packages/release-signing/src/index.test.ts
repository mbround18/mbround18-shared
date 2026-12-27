import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { isSigned, NAMESPACE, openRelease, ReleaseError, sha256 } from "./index.ts";

interface Vectors {
  signatures: { name: string; data: string; signature: string; keys: string[]; namespace: string; signed: boolean }[];
  releases: { name: string; list: string; signature: string; repo: string; keys: string[]; result: string }[];
}

// The Rust crate reads the same file, so the two passing means Rust and Node trust the same releases.
const vectors = JSON.parse(
  readFileSync(new URL("../../../crates/mbr-release-signing/fixtures/vectors.json", import.meta.url), "utf8"),
) as Vectors;

test.each(vectors.signatures)("signature: $name", ({ data, signature, keys, namespace, signed }) => {
  expect(isSigned(Buffer.from(data), signature, keys, namespace)).toBe(signed);
});

test.each(vectors.releases)("list: $name", ({ list, signature, repo, keys, result }) => {
  const open = () => openRelease(Buffer.from(list), signature, repo, keys);
  if (result === "ok") {
    expect(open()).toMatchObject({ repo, version: "1.2.3", date: "2027-01-01" });
    expect(open().files["app.zip"]).toBe(`sha256:${"ab".repeat(32)}`);
    return;
  }
  let error: unknown;
  try {
    open();
  } catch (caught) {
    error = caught;
  }
  expect(error).toBeInstanceOf(ReleaseError);
  expect((error as ReleaseError).code).toBe(result);
});

test("any flipped bit or cut is refused", () => {
  const good = vectors.signatures[0];
  if (!good) throw new Error("no vectors");
  const data = Buffer.from(good.data);
  const raw = Buffer.from(good.signature.replace(/-----.*-----|\s/g, ""), "base64");
  const check = (bytes: Uint8Array) =>
    isSigned(
      data,
      `-----BEGIN SSH SIGNATURE-----\n${Buffer.from(bytes).toString("base64")}\n-----END SSH SIGNATURE-----\n`,
      good.keys,
      NAMESPACE,
    );
  expect(check(raw)).toBe(true);
  for (let at = 0; at < raw.length; at++) {
    for (let bit = 0; bit < 8; bit++) {
      const bad = Buffer.from(raw);
      bad.writeUInt8(raw.readUInt8(at) ^ (1 << bit), at);
      expect(check(bad), `bit ${String(bit)} of byte ${String(at)}`).toBe(false);
    }
    expect(check(raw.subarray(0, at)), `cut at ${String(at)}`).toBe(false);
  }
  // The text as well, wherever it is cut. Only the last line break can go.
  for (let at = 0; at < good.signature.length - 1; at++) {
    expect(isSigned(data, good.signature.slice(0, at), good.keys, NAMESPACE), `armor cut at ${String(at)}`).toBe(false);
  }
});

test("a digest is written as the list writes it", () => {
  expect(sha256(Buffer.from("abc"))).toBe("sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
});
