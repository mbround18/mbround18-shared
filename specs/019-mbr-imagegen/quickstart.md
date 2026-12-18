# Quickstart: validating mbr-imagegen

Prerequisites: the repository toolchain. No GPU, ComfyUI or Docker is needed.

| Check | Command | Expect |
|---|---|---|
| Unit, integration and conformance tests | `cargo test -p mbr-imagegen --all-features` | All pass: workflow (US3, SC-003), in-memory (US1), fake ComfyUI (US2, SC-002, SC-004), leaks (SC-005), health registry (US1-6). |
| Determinism (SC-006) | `for i in $(seq 10); do cargo test -q -p mbr-imagegen --all-features || break; done` | 10 green runs. |
| Port with no features | `cargo check -p mbr-imagegen --no-default-features` | Builds without reqwest (`cargo tree -p mbr-imagegen -e normal -i reqwest` is empty). |
| Lint | `cargo clippy -p mbr-imagegen --all-targets --all-features -- -D warnings` | Clean. |
| Docs | `cargo test -p mbr-imagegen --all-features --doc` and `make llms-check` | README and `llms.md` examples compile; `llms.txt` is current. |
| Policy (SC-008) | `cargo deny check` | No new exceptions. |

For the guide to wiring a real ComfyUI, see `docs/guides/imagegen.md`.
