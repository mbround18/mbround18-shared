# Test ledger: slam-usa → shared crates (SC-002)

Every slam test file, where its tests went, and why any were dropped. A slam test counts as "kept" when a test with the same name, or the named replacement, exists in the new unit.

## mbr-mail ← `libs/mail`

| slam | new | notes |
|---|---|---|
| `src/lib.rs` unit tests (2) | `tests/message.rs`, `tests/select.rs` | Kept by name. |
| — | `tests/{memory,resend,smtp,select,message}.rs` | New: memory outbox order and `fail_next`; Resend over wiremock (body, auth header, key never in an error); a loopback SMTP fake; `MAIL_PROVIDER` handling; recipient limits and CR/LF subjects. |

## mbr-botcheck ← `libs/botcheck`

| slam | new | notes |
|---|---|---|
| `src/lib.rs` unit tests (8) | `tests/pow.rs` | All 8 kept by name. |
| — | `tests/ledger.rs`, `tests/select.rs` | New: expiry under a fake clock, single use, a concurrent double verify, eviction at the cap, `BOT_CHECK_PROVIDER` and `BOT_CHECK_BITS`. |

## mbr-textcheck ← `libs/textcheck`

| slam | new | notes |
|---|---|---|
| `src/lib.rs` unit tests (18) | `tests/check.rs`, `tests/words.rs` | 10 kept by name. |
| `every_shipped_entry_flags_its_own_category` | `every_fixture_entry_flags_its_own_category` | Runs against the invented-term fixture. |
| `every_shipped_line_parses_into_a_known_category` | `the_fixture_parses_with_its_caller_chosen_categories` | Categories are now chosen by the caller. |
| `the_other_checks_still_run_beside_the_shipped_list` | `check_runs_the_detectors_and_never_reports_a_word` | Same assertion; it also checks that `check` never reports `Word`. |
| `the_test_list_skips_unknown_categories_and_lines_without_a_tab` | `a_line_without_a_tab_is_an_error_naming_the_line_not_the_term`, `a_bad_category_is_an_error_naming_the_line_not_the_term` | Behaviour change: a malformed line is now an error, not silently skipped. |
| `the_shipped_list_has_no_duplicates_even_after_folding` | dropped | The shipped list is not ported. |
| `the_shipped_list_keeps_its_header_and_names_its_source` | dropped | The shipped list is not ported. |
| `our_own_threat_phrases_flag_as_threat` | dropped | It tests real flagged terms from the shipped list. |
| `ordinary_show_talk_is_not_flagged` | dropped | It is a false-positive check against the shipped list. |

## mbr-ffmpeg ← `libs/ffmpeg`, `libs/proto/src/media.rs`

| slam | new | notes |
|---|---|---|
| `src/probe.rs` unit tests (15) | `tests/probe.rs` | Kept by name; the fixtures are in `tests/fixtures/probe/`. |
| `src/plan.rs` unit tests | `tests/plan.rs` | Kept. Three are renamed to drop the slam rate-control name (`rate_control_per_step`, `a_shrunken_ladder_is_obeyed`, `the_ladder_arguments`). The `ImagePurpose` tests now use `ImageSpec::avatar()`/`banner()` with the same numbers. |
| `src/location.rs` unit tests (4) | `tests/location.rs` | Kept by name. |
| `src/run.rs` unit tests | `src/run.rs` (in-module), `tests/run.rs`, `tests/span.rs` | Tests of the private runner stay in the module. Timeout and stall now expect `Timeout`; a missing program now expects `ToolUnavailable`. |
| `tests/transcode.rs` (8), `tests/refuse.rs` (5) | same files | Gated behind the `integration` feature instead of `#[ignore]`. They skip when ffmpeg is absent. |
| `proto/media.rs`: `the_ceilings_are_the_alphas` | `tests/types.rs` (`limits_default_and_its_wire_shape`, `failure_codes_are_snake_case_and_only_the_environment_retries`, `probe_reads_camel_case`) | Limits, FailureCode and Probe shapes are kept. |
| `proto/media.rs`: `the_streams_match_the_contract`, `the_job_and_results_match_the_contract`, `image_messages_match_the_contract`, `the_check_messages_round_trip_and_carry_no_location`, `a_result_without_a_hash_still_reads` | dropped | JetStream subjects and job messages stay with slam (R6). |
| `proto/media.rs`: `a_crop_stays_inside_the_picture` | `tests/plan.rs` (`Crop::is_valid`) | It is now a method on the crate's `Crop`. |

## mbr-event-feeds ← `libs/ical`, `libs/schemaorg`

| slam | new | notes |
|---|---|---|
| `libs/schemaorg/src/tests.rs` (5) | `tests/schemaorg.rs` | All kept by name. |
| `libs/ical/src/tests.rs` (17) | `tests/ical.rs` | 11 kept by name. |
| `utc_times_stay_utc_whatever_the_venue`, `tzid_times_resolve_in_their_own_zone_not_the_venues`, `floating_times_resolve_in_the_venue_zone` | `…_default_zone`, `…_not_the_default`, `…_in_the_default_zone` | Renamed because the parameter is now `default_tz`. |
| `an_unknown_tzid_is_read_as_utc_and_flagged_for_adjustment` | `an_unknown_tzid_skips_that_event_only` | Behaviour change: an unknown zone skips the event with `SkipReason::UnknownZone`. |
| `a_time_in_the_spring_gap_uses_the_offset_before_the_gap` | `a_time_in_the_spring_gap_moves_forward_to_the_transition` | Behaviour change, matching `mbr-gatherings`. |
| `a_time_in_the_fall_overlap_is_the_first_occurrence` | `a_start_in_the_fall_overlap_is_the_first_occurrence`, `an_end_in_the_fall_overlap_is_the_second_occurrence` | An end time in the fold now takes the later instant. |
| — | `zone_names_are_exact_case_and_placeholders_are_unknown`, `an_unknown_default_zone_is_an_error`, `an_end_in_an_unknown_zone_is_dropped` | New. |

## @mbround18/a11y ← `packages/a11y`

| slam | new | notes |
|---|---|---|
| `test/contrast.test.ts` (9) | `test/contrast.test.ts` (13) | Vitest; 4 tests added. |
| `test/axe.test.ts` (3) | `test/axe.test.ts` (5) | 2 tests added. |
| `test/exceptions.test.ts` (13) | `test/exceptions.test.ts` (15) | 2 tests added. |
| `test/reporter.test.ts` (4) | `test/reporter.test.ts` (4) | Kept. |
| `test/probes.test.ts` (8) | `e2e/probes.spec.ts` (8) | They need a browser, so they run under Playwright. |
| `test/settle.test.ts` (6) | `e2e/settle.spec.ts` (6) | Same as above. |
| — | `e2e/check.spec.ts` | New adapter specs. The specs run with `make e2e-a11y` and in the CI job `e2e-a11y`. |
