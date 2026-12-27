# @mbround18/release-signing

Checks that a release was signed by its developer before your program installs it. The signature comes from `ssh-keygen -Y sign` with an Ed25519 key, over a list of the release's files and their digests. Uses only `node:crypto`.

```ts
import { openRelease, sha256 } from "@mbround18/release-signing";

const release = openRelease(list, signature, "owner/app", KEYS); // throws ReleaseError
const good = release.files["app.zip"] === sha256(zip);
```

Guide, with making keys and signing: [`docs/guides/release-signing.md`](../../docs/guides/release-signing.md). In Rust, use [`mbr-release-signing`](../../crates/mbr-release-signing/README.md); both pass the same test vectors.
