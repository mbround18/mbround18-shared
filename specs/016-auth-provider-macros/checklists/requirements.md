# Specification Quality Checklist: Declarative Auth Provider Wiring with Roles, Groups and Passkey Approval

**Purpose**: Validate specification completeness and quality before proceeding to planning
**Created**: 2026-11-24
**Feature**: [spec.md](../spec.md)

## Content Quality

- [x] No implementation details (languages, frameworks, APIs)
- [x] Focused on user value and business needs
- [x] Written for non-technical stakeholders
- [x] All mandatory sections completed

## Requirement Completeness

- [x] No [NEEDS CLARIFICATION] markers remain
- [x] Requirements are testable and unambiguous
- [x] Success criteria are measurable
- [x] Success criteria are technology-agnostic (no implementation details)
- [x] All acceptance scenarios are defined
- [x] Edge cases are identified
- [x] Scope is clearly bounded
- [x] Dependencies and assumptions identified

## Feature Readiness

- [x] All functional requirements have clear acceptance criteria
- [x] User scenarios cover primary flows
- [x] Feature meets measurable outcomes defined in Success Criteria
- [x] No implementation details leak into specification

## Notes

- This workspace is a developer-facing library, so its "users" are service authors and operators. Following the convention set by 006-auth, the spec names existing crates (`mbr-auth-core`, `mbr-auth-axum`), the target framework (Axum/Tower) and env-var naming, because those are the product surface and the user's explicit scope. Macro syntax, type names and crate layout are left to `/speckit-plan`.
- Compile-time vs runtime validation is split explicitly: declaration errors fail at compile time (FR-005), and role/group names are runtime-only (FR-021 mitigation).
- Defaults chosen without asking: subgroup inheritance on by default (FR-014), 256-entry membership caps (FR-016), GitHub/Discord membership mapping opt-in (FR-025), single-provider legacy paths preserved (FR-008).
- Revision 2 (passkeys) re-validated: all items still pass. More defaults chosen without asking: per-request approval is the default mode (window mode opt-in, capped at 15 min), unused approvals expire after 2 min, the action digest covers method + route + path params + body digest for non-GET requests, bearer callers are denied unless explicitly exempted, and approval fails closed for users without a passkey. Approval is usable without the macro (FR-042), so it stays an optional layer as requested.
