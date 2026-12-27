# Changelog entries

Add one file per change here instead of editing `CHANGELOG.md`, so two pull requests never touch the same lines. Name it after your branch or spec, for example `049-audiotap.md`:

```markdown
### Added

- `mbr-example` (049): what someone using it can now do.
```

The headings are `Added`, `Changed`, `Deprecated`, `Removed`, `Fixed` and `Security`. A file can have several.

`make changelog` checks the files and prints what the next release would list. `make release-version` moves them into `CHANGELOG.md` and deletes them.
