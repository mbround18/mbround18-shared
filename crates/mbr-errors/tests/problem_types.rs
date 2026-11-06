//! `set_problem_types` is process-wide, so this is the only test binary that calls it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_errors::{ApiError, ErrorFormat, ProblemTypes, set_default_format, set_problem_types};

#[test]
fn problem_types_and_default_format() {
    set_problem_types(ProblemTypes::new().with("user_not_found", "https://errors.example/user"))
        .unwrap();
    assert!(set_problem_types(ProblemTypes::new()).is_err());
    assert_eq!(mbr_errors::default_format(), ErrorFormat::Simple);
    set_default_format(ErrorFormat::Problem).unwrap();
    assert_eq!(
        set_default_format(ErrorFormat::Simple),
        Err(ErrorFormat::Problem)
    );

    let rendered = ApiError::not_found("user_not_found", "no such user").render();
    assert_eq!(rendered.content_type, "application/problem+json");
    assert!(
        rendered
            .body
            .starts_with(r#"{"type":"https://errors.example/user","title":"Not Found""#),
        "{}",
        rendered.body
    );
    let other = ApiError::conflict("dup", "dup").render();
    assert!(
        other.body.starts_with(r#"{"type":"about:blank""#),
        "{}",
        other.body
    );
    // Per-error override still works.
    let simple = ApiError::conflict("dup", "dup")
        .format(ErrorFormat::Simple)
        .render();
    assert_eq!(simple.content_type, "application/json");
}
