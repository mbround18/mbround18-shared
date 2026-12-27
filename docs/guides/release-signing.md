# Checking that a release is really yours

A program that updates itself should install only what its developer signed. A checksum on the download page isn't enough: whoever can replace the download can replace the checksum. `mbr-release-signing` (Rust) and `@mbround18/release-signing` (Node) check a signature made with a key that never leaves the developer.

## What a release carries

Two extra assets beside the usual ones:

- `release.json`, the list:

  ```json
  {"repo":"owner/app","version":"1.2.3","date":"2027-01-01","files":{"app.zip":"sha256:…"}}
  ```

- `release.json.sig`, the signature of exactly those bytes.

The list names the repository, so a signature can't be moved to another project.

## Make a key once

```sh
ssh-keygen -t ed25519 -C "release" -f ~/.ssh/release
ssh-keygen -t ed25519 -C "release spare" -f ~/.ssh/release-spare
```

Give both a passphrase and keep the spare offline. Put both `.pub` lines in your program. If you lose the first key, sign with the spare: installed programs already trust it. To replace a key, ship the new public line in a release signed with an old one.

## Sign a release

Build the files, write `release.json`, then:

```sh
ssh-keygen -Y sign -f ~/.ssh/release -n release@mbround18 release.json
```

This writes `release.json.sig`. Upload both without changing a byte of the list.

Sign on your own machine, not in CI: a key that CI holds can be used by anyone who gets into CI.

## Check before installing

Download the two assets and the file you need, then in Rust:

```rust
use mbr_release_signing::{open_release, sha256};

let release = open_release(&list, &signature, "owner/app", &KEYS)?;
if release.files.get("app.zip") != Some(&sha256(&zip)) {
    return Err(UpdateError::WrongFile);
}
```

Or in Node:

```ts
import { openRelease, sha256 } from "@mbround18/release-signing";

const release = openRelease(list, signature, "owner/app", KEYS);
if (release.files["app.zip"] !== sha256(zip)) throw new Error("app.zip is not the file that was signed");
```

Pass the list as the bytes you downloaded. Parsing it and writing it out again changes them.

| Error | Node `code` | Meaning |
|---|---|---|
| `NotSigned` | `not-signed` | No trusted key signed this as a release, or the signature is damaged |
| `NotARelease` | `not-a-release` | It is signed, but the list is malformed |
| `OtherRepo` | `other-repo` | It is a signed release of another repository |

## What you still have to check

- **The version.** An old release stays validly signed, so refuse one that isn't newer than what is installed. Otherwise someone could offer you an old version with a known hole.
- **The file.** The signature covers the list. The digest comparison above is what ties the file to it.

The check does no downloading and reads no files, so timeouts and size limits are yours too.
