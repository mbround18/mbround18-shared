# Quickstart: validating the slam harvest

Run each unit's slice as it lands, then run the batch gate once at the end.

```bash
# mail
cargo test -p mbr-mail --all-features
cargo tree -p mbr-mail --no-default-features | grep -E 'lettre|reqwest' && echo FAIL || echo ok

# bot check, text check, event feeds (pure; text check and feeds also build for wasm)
cargo test -p mbr-botcheck -p mbr-textcheck -p mbr-event-feeds
cargo check -p mbr-textcheck -p mbr-event-feeds --target wasm32-unknown-unknown

# media (encode tests need ffmpeg/ffprobe; they skip when the tools are absent)
cargo test -p mbr-ffmpeg
cargo test -p mbr-ffmpeg --features integration

# a11y
pnpm --filter @mbround18/a11y check && pnpm --filter @mbround18/a11y test

# no slam leftovers (SC-004)
grep -rniE 'slam|SLAM-USA' crates/mbr-{mail,botcheck,textcheck,ffmpeg,event-feeds} packages/a11y docs/guides && echo FAIL || echo ok

# batch gate
make check && make llms-check
```

Expected results:
- Every command prints ok.
- `make deny` reports no new exceptions.
- Each unit has a README catalogue row and a `docs/guides/*.md` page.
