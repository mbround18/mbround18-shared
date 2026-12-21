# Managing model files with mbr-models

`mbr-models` keeps model files in one place and checks them before anything loads them. The place is your Hugging Face cache (`~/.cache/huggingface/hub`), so the models you already downloaded are used where they are, and anything this crate downloads works with transformers, diffusers or `hf` too. Crate reference: [`crates/mbr-models/llms.md`](../../crates/mbr-models/llms.md).

## 1. How it fits together

- A **manifest** describes one entry: where it comes from, the exact revision, and every file's size and SHA-256. The generator crates ship manifests for their models; you can write your own.
- The **store** is the Hugging Face cache plus a small records folder next to it (`~/.cache/huggingface/mbr`).
- **Opening** an entry checks it. The first time, every file is hashed; after that, a stamp of each file's identity (device, inode, size, modification time) stands in for the hash, so opening a 33 GB model takes milliseconds. If a file changes in any way, it is hashed again.
- An open entry is **in use** until the handle is dropped. Nothing, in this process or any other, can remove it meanwhile.

## 2. Use a model

With the `download` feature, `ensure` fetches whatever is missing and then opens the entry:

```rust,ignore
use mbr_models::{Fetch, Store};

let store = Store::builder().finish()?;
let fetch = Fetch::default()
    .progress(|p| eprintln!("{}: {} of {} bytes", p.entry, p.done, p.total))
    .cancel(cancel.clone());
let installed = store.ensure(&mbr_imagegen::local::models::z_image_turbo(), &fetch).await?;
load_from(installed.dir());
```

The generators wrap this for you: `mbr_imagegen::local::LocalGenerator::from_store` and `mbr_videogen::local::LocalVideoGenerator::from_store` (feature `models` on each).

Downloads are safe to interrupt. A partial file stays as `<blob>.incomplete` and the next run continues from where it stopped. Nothing appears under its real name until its hash matches. Two programs asking for the same model download it once, and that includes a `hf download` running at the same time, because the crate takes the cache's own lock files. If the disk lacks room for what is missing plus 1 GiB, it stops before downloading anything.

## 3. Gated models and tokens

The crate sends a token if it finds one, in this order: `HF_TOKEN`; the file named by `HF_TOKEN_PATH`; `~/.cache/huggingface/token`, which `hf auth login` writes; or the deprecated `HUGGING_FACE_HUB_TOKEN`. The token goes only to the Hub's own host: the download redirects to a CDN, and the CDN never sees it. It never appears in errors, logs or debug output. Accepting a model's terms is up to you, on its page; until you do, the download fails with `forbidden`.

## 4. Offline

Set `HF_HUB_OFFLINE=1`, or call `.offline(true)` on the builder, or build without `download`. `ensure` then works like `open`: a model that is already there opens, and a missing one fails at once with `offline`, naming it.

## 5. Derived copies, adapters and assets

The store holds more than published models:

- **Derived copies**, such as the bf16 Z-Image. `Manifest::derived_from_dir(name, converter, sources, dir)` records which source files the copy came from and which converter made it. `list` shows the copy as `Orphaned` once its source is removed. `Listing::stale_against(&converter)` tells you whether a newer converter would make it differently.
- **Adapters** (`LoRA`s). `Manifest::adapter_from_safetensors(name, path)` reads the base model, trigger words and licence from the file's own metadata. Generators don't load adapters yet; the store keeps them ready.
- **Assets**, such as fonts, so SVG renders look the same on every machine. Use `Manifest::from_dir(name, Kind::Asset, dir)`, or a manifest with `type = "url"` and an `https` URL for each file.

Entries that don't come from a Hugging Face repository live under `models--local--<name>` in the cache, so other tools list them as `local/<name>`.

## 6. Bring in files you already have

Files already in the Hugging Face cache need nothing: the first `open` checks them in place.

For files elsewhere, `import` checks each one against the manifest and hard-links it in, so it takes no extra space. Across filesystems it copies instead, or you can ask for `Import::Copy` or `Import::Move`. A file that doesn't match is left where it is and reported. Two examples help from the command line:

```sh
# Print a manifest for a repository (development; commit the output).
cargo run -p mbr-models --features download --example pin -- \
    Lightricks/LTX-Video main ltx-video-13b ltxv-13b-0.9.8-distilled-fp8.safetensors
# Check a manifest in place, or import it from a folder, then list the store.
cargo run --release -p mbr-models --features download --example adopt -- ltx-video-13b.toml ~/models/ltx
```

## 7. See and tidy up

```rust,ignore
for entry in store.list()? {
    println!("{} {} {} bytes, last used {:?}", entry.name, entry.repo, entry.size, entry.last_used);
}
let report = store.verify(&manifest).await?; // hashes every file
let freed = store.remove(&manifest)?;        // refused while in use
```

`remove` deletes only what no other snapshot uses, so removing one model never breaks another that shares a file.

## 8. Errors

| Code | Meaning | What to do |
|---|---|---|
| `not_installed` | A file is missing and nothing may download it | Use `ensure`, or import the files |
| `offline` | A download was needed and the store is offline | Go online, or import the files |
| `checksum_mismatch` / `size_mismatch` | A file doesn't match its manifest | Run `ensure` again; damaged files are replaced |
| `insufficient_space` | Not enough disk for what is missing | Free space, or move `HF_HUB_CACHE` to a larger disk |
| `in_use` | Something holds the entry | Drop the handle, or stop the other program |
| `forbidden` | The Hub refused | Log in, or accept the model's terms |
| `not_found` / `unreachable` | The source has no such file, or failed | Check the manifest; retry later |
