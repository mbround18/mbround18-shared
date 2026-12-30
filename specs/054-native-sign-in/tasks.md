# Tasks: Native sign-in

- [ ] T001 Crate skeleton and workspace entry
- [ ] T002 Tests against a real host: sign-in, resource, `state`, `iss`, decline, timeout
- [ ] T003 Tests for sharing: one refresh among tasks and among processes, dropped caller, two resources
- [ ] T004 Tests for endings: revoked, refused token, 429, 503, unreachable
- [ ] T005 Tests for safety: file modes, plain `http`, foreign endpoints, nothing secret in errors, `Debug` or logs
- [ ] T006 `mbr-auth-native`
- [ ] T007 Dependency check in `make deps-check`
- [ ] T008 README, `llms.md`, guide, changelog
- [ ] T009 Targeted checks, then `make check` once
