# Test ledger: thunderforge-imagegen → mbr-imagegen (FR-003)

The baseline is ThunderForgeVTT `crates/thunderforge-imagegen` at `bf0234b1`. A baseline test counts as kept when a test with the same intent exists under the new name given here.

## Port (`src/lib.rs`)

| baseline | new | notes |
|---|---|---|
| `every_error_has_a_fail_route_code` | `tests/port.rs::every_error_has_a_stable_code` | Checks against the FR-008 set instead of ThunderForge's `protocol::FAIL_CODES`. |
| `fingerprint_is_prefixed_hex` | `tests/port.rs::fingerprint_is_prefixed_hex` | Kept. |

## In-memory generator (`src/mem.rs`)

| baseline | new | notes |
|---|---|---|
| `paints_a_png_and_reports_the_seed` | `tests/mem.rs::returns_the_fixed_png_and_reports_the_seed` | Changed: the fixed PNG replaces the seed-coloured quarter-size picture (research R10), so there is no size assertion. |
| `cancels_promptly` | `tests/mem.rs::cancels_promptly` | Kept, on the paused clock. |
| `switches` | `tests/mem.rs::switches` | Kept. |

## Workflow loader (`src/workflow.rs`)

| baseline | new | notes |
|---|---|---|
| `fills_typed_values` | `tests/workflow.rs::fills_typed_values` | Kept. |
| `a_hostile_prompt_cannot_change_the_tree` | `tests/workflow.rs::a_hostile_prompt_cannot_change_the_tree` | Kept, and widened to 24 descriptions (SC-003). |
| `refuses_what_it_cannot_use` | `tests/workflow.rs::refuses_what_it_cannot_use` | Kept. |
| `reads_and_strips_the_capability_statement` | `tests/workflow.rs::underscore_entries_are_metadata_and_never_sent` | Generalised: any `_` entry is metadata (research R4). |
| `no_statement_is_unknown` | — | Dropped: ThunderForge's statement semantics stay in ThunderForge. |
| `a_malformed_statement_is_refused_by_name` | — | Dropped for the same reason; the crate no longer interprets metadata. |

## ComfyUI adapter (`src/comfyui_tests.rs`)

| baseline | new | notes |
|---|---|---|
| `generates_through_prompt_history_and_view` | `tests/comfyui.rs::generates_through_prompt_history_and_view` | Kept. |
| `refusals_and_failures_map_to_their_errors` | `tests/comfyui.rs::refusals_and_failures_map_to_their_errors` | Kept. |
| `a_dead_comfyui_is_unreachable_and_says_no_address` | `tests/comfyui.rs::a_dead_comfyui_is_unreachable_and_says_no_address` | Kept. |
| `cancel_interrupts_only_its_own_running_prompt` | `tests/comfyui.rs::cancel_interrupts_only_its_own_running_prompt` | Kept. |
| `cancel_of_a_queued_prompt_deletes_it_and_interrupts_nothing` | `tests/comfyui.rs::cancel_of_a_queued_prompt_deletes_it_and_interrupts_nothing` | Kept. |
| `describe_reports_the_workflow_statement_unless_overridden` | — | Dropped: `GeneratorInfo` no longer carries ThunderForge's negative-prompt statement. |

## Not moved

`src/worker_tests.rs` and the `protocol` unit tests cover the worker loop and the wire types, which stay in ThunderForge (FR-003). `tests/shipped_workflows.rs` covers ThunderForge's own workflow files and stays there; `tests/workflow.rs` carries equivalent fixtures.

## New

`tests/comfyui.rs` adds a path prefix, a run with no `$seed`, a cap sweep (SC-004), an unreadable queue on cancel, a cancel before submit, and a hung ComfyUI timing out. `tests/leaks.rs` covers SC-005, `tests/health.rs` covers the `mbr-health` registry, and conformance runs over both adapters.
