//! `ProjectSpec::validate` and `MbrSource::from_str`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use mbr_gen::{Capability, Error, Kind, MbrSource};

#[test]
fn bad_names_are_rejected() {
    for name in [
        "Roanoke",
        "9lives",
        "a b",
        "",
        "fn",
        "core",
        "trailing-",
        "-lead",
    ] {
        let mut spec = common::spec(Kind::Lib, &[]);
        spec.name = name.to_owned();
        assert!(
            matches!(spec.validate(), Err(Error::InvalidName { .. })),
            "{name:?} was accepted"
        );
    }
    for name in ["roanoke", "my-app", "my_app2"] {
        let mut spec = common::spec(Kind::Lib, &[]);
        spec.name = name.to_owned();
        assert!(spec.validate().is_ok(), "{name:?} was rejected");
    }
}

#[test]
fn lib_takes_no_capabilities() {
    let mut spec = common::spec(Kind::Lib, &[]);
    spec.with.insert(Capability::Postgres);
    match spec.validate() {
        Err(Error::Incompatible {
            capability,
            kind,
            allowed,
        }) => {
            assert_eq!(capability, Capability::Postgres);
            assert_eq!(kind, Kind::Lib);
            assert_eq!(allowed, Vec::<Capability>::new());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn mcp_kind_rejects_postgres() {
    let mut spec = common::spec(Kind::Mcp, &[]);
    spec.with.insert(Capability::Postgres);
    assert!(matches!(spec.validate(), Err(Error::Incompatible { .. })));
}

#[test]
fn outbox_implies_postgres_and_nats() {
    let spec = common::spec(Kind::Service, &[Capability::Outbox]);
    assert!(spec.has(Capability::Postgres));
    assert!(spec.has(Capability::Nats));
}

#[test]
fn web_kind_adds_web() {
    assert!(common::spec(Kind::Web, &[]).has(Capability::Web));
    assert!(!common::spec(Kind::Service, &[]).has(Capability::Web));
}

#[test]
fn mbr_source_parses() {
    assert_eq!(
        "crates-io".parse::<MbrSource>().unwrap(),
        MbrSource::CratesIo
    );
    assert_eq!("git".parse::<MbrSource>().unwrap(), MbrSource::default());
    assert_eq!(
        "path=/x".parse::<MbrSource>().unwrap(),
        MbrSource::Path("/x".into())
    );
    assert_eq!(
        "git=https://e.x/r@v1".parse::<MbrSource>().unwrap(),
        MbrSource::Git {
            url: "https://e.x/r".into(),
            tag: "v1".into()
        }
    );
    for bad in ["foo", "path=", "git=nourl"] {
        assert!(bad.parse::<MbrSource>().is_err(), "{bad}");
    }
}
