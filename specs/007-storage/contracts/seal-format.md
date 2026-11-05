# Contract: Seal format MS1

## Byte layout

```
offset  len  field          notes
0       3    magic          ASCII "MS1"
3       2    key_version    u16 big-endian; KeyRing version that wrapped the data key
5       24   wrap_nonce     XChaCha20-Poly1305 nonce for the key wrap
29      48   wrapped_dk     XChaCha20-Poly1305(master[key_version], wrap_nonce, aad_wrap, dk) = 32 bytes ct + 16 bytes tag
77      24   nonce          XChaCha20-Poly1305 nonce for the payload
101     n+16 ct             XChaCha20-Poly1305(dk, nonce, aad_data, plaintext) = n bytes ct + 16 bytes tag
```

Header length 101; minimum valid blob 117 bytes (empty plaintext). Anything shorter, or with a different magic, is `SealError::Malformed("header")`. An unknown `key_version` is `SealError::UnknownKeyVersion(v)`. Any authentication failure (wrap or payload) is `SealError::Tampered` with no further detail.

`dk` (data key) is 32 fresh random bytes from the `RandomSource` for every `seal`; nonces are 24 fresh random bytes each. Random bytes are never reused across the two encryptions.

## AAD rules

`canon(binding)` for `RecordBinding { table, id, tenant, schema_version }`:

```
"mbr-seal-binding/1" (18 bytes, no terminator)
u32 BE len(table)  || table bytes
u32 BE len(id)     || id bytes
u8 tenant_present (0x00 | 0x01) || [ u32 BE len(tenant) || tenant bytes ]   (only when present)
u32 BE schema_version
```

- `aad_wrap = canon(binding) || "MS1" || key_version (u16 BE)`
- `aad_data = canon(binding) || "MS1"`

Consequences the tests assert:
- Changing any binding field (including `tenant: None` ↔ `Some("")`) makes `open` fail with `Tampered`.
- Swapping `wrapped_dk`/`wrap_nonce` from another record's blob fails (`aad_wrap` differs).
- Changing `key_version` to another valid version fails (`aad_wrap` differs) rather than decrypting with the wrong key.
- `rewrap` rewrites bytes 3..77 only; `nonce || ct` is byte-identical before and after, and `open` under the new version returns the same plaintext.
- Flipping any single byte of a valid blob yields `Malformed` (bytes 0..3) or `Tampered` (everything else); the KAT suite iterates every offset of a short vector.

## Known-answer vectors (`tests/vectors/ms1.json`)

Generated once with `FakeRandom::from_seed(7)` and a fixed master key `0x00..0x1f`; each vector has `binding`, `plaintext_hex`, `blob_hex`, `key_version`. The implementation must reproduce `blob_hex` exactly from the same seed (the fake RNG hands out `dk`, `wrap_nonce`, `nonce` in that order) and open it. Vectors cover: empty plaintext, 1 byte, 1 MiB, tenant present/absent, `schema_version` 0 and `u32::MAX`, key versions 1 and 65535.

## Master key material

| Source | Accepted | Rejected |
|---|---|---|
| file (`from_file`) | exactly 32 raw bytes; or 64 hex chars with optional single trailing `\n` | any other length → `InvalidKeyMaterial` (message never echoes bytes) |
| file mode | `mode & 0o077 == 0` (0400, 0600) | otherwise `InsecureKeyFile { path, mode }` unless `allow_permissive_mode`, which downgrades to one `warn!` |
| env (`from_env("MASTER_KEY")`) | `MASTER_KEY` = 64 hex; `MASTER_KEY_FILE` = path to a file as above (mode checked); `MASTER_KEY_BASE64` = base64 of 32 raw bytes | resolution order and errors from `mbr-config::env` |
| `KeyRing::from_env()` | `MASTER_KEY` + `MASTER_KEY_VERSION` (default `1`) as primary; `MASTER_KEY_V<n>` for each `n` in `1..primary` that is set, as retired | duplicate version → `Config` |

`MasterKey` and the data key live in `Zeroizing` buffers; `open` returns `Zeroizing<Vec<u8>>`; `Debug` prints `[REDACTED]`.

## Legacy readers (read-only)

| Feature | Format | Function | Notes |
|---|---|---|---|
| `legacy` | finops: `0x01 || nonce(24) || ct` | `legacy::open_finops_v1(key, aad, blob)` | caller passes finops' own AAD bytes |
| `legacy` | fathom: `"KS1" || wrap_nonce(24) || wrapped_dk(48) || nonce(24) || ct` | `legacy::open_fathom_ks1(key, aad, blob)` | caller passes fathom's AAD bytes for both layers |
| `unbound-aad` | viki: `v1:<b64 nonce>:<b64 ct>` (standard base64, padded) | `Legacy::viki_v1(key, s)` | empty AAD; `SealerBuilder::unbound_aad()` logs `warn!` once at build; `Sealer::seal` never writes this format |

Migration pattern (guide): `let pt = Legacy::viki_v1(&old_key, &s)?; let blob = sealer.seal(&binding, &pt)?;`.

## Performance

`seal` + `open` of 10 MiB must complete in < 100 ms on CI (SC-004); the implementation uses the one-shot `encrypt`/`decrypt` API with a pre-allocated output buffer (`Vec::with_capacity(101 + n + 16)`).
