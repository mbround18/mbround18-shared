## Purpose
Check that a release was signed by its developer before installing it. `openRelease(list: Uint8Array, signature: string, repo: string, keys: readonly string[]): Release` verifies the armored SSH signature (`ssh-keygen -Y sign -n release@mbround18`) over the exact bytes of `release.json`, only then parses it, then checks `repo`. `Release` is `{ repo, version, date, files: Record<name, "sha256:<hex>"> }`. `isSigned(data, armored, keys, namespace): boolean` is the check alone, for any namespace; malformed input is `false`, it never throws. `sha256(data)` writes a digest as the list does. Keys are `.pub` lines; Ed25519 with SHA-512 only. The Rust twin is `mbr-release-signing`.

## When not to use
- It does not sign, download or read files. Sign with `ssh-keygen` on the developer's machine; see `docs/guides/release-signing.md`.
- It does not stop a downgrade: an old release is still validly signed. Compare `version` with what is installed.
- A valid list says nothing about a file until you compare `release.files[name]` with `sha256(bytes)`.
- Do not pass `JSON.stringify(await response.json())` as the list; the signature covers the original bytes.
- Not for browsers: it needs `node:crypto`. Use the Rust crate through WASM there.

## Features
- Functions: `openRelease`, `isSigned`, `sha256`.
- Constants: `LIST` (`release.json`), `SIGNATURE` (`release.json.sig`), `NAMESPACE` (`release@mbround18`).
- `ReleaseError` with `code`: `"not-signed"`, `"not-a-release"` or `"other-repo"`.

## Environment
None. Node 24 or later, no dependencies.

## Wiring example
```ts
import { LIST, openRelease, sha256, SIGNATURE } from "@mbround18/release-signing";

const KEYS = ["ssh-ed25519 AAAA… release", "ssh-ed25519 AAAA… release spare"];
const asset = async (name: string) => new Uint8Array(await (await fetch(`${base}/${name}`)).arrayBuffer());

const list = await asset(LIST);
const release = openRelease(list, new TextDecoder().decode(await asset(SIGNATURE)), "owner/app", KEYS);
const zip = await asset("app.zip");
if (release.files["app.zip"] !== sha256(zip)) throw new Error("app.zip is not the file that was signed");
```

## Test adapter
None needed; it is pure. Pass your own test keys: `ssh-keygen -q -t ed25519 -N "" -f key`, then `ssh-keygen -Y sign -f key -n release@mbround18 release.json`.
