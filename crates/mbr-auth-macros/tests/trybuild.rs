//! 016 T031: compile errors for every declaration-macro misuse in
//! `contracts/declaration-macro.md` and for guard-macro misuse. The fixtures use
//! mbr-auth-providers with default features only, so `github` and `passkeys` are off.

#[test]
fn ui() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
}
