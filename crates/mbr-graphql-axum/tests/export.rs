//! `export-schema`: atomic file write or stdout (US3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_graphql_axum::export::{ExportSchemaArgs, run_export, run_export_to};

const SDL: &str = "type Query {\r\n  ping: String!\r\n}\n\n";

#[test]
fn out_creates_directories_and_normalises() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a/b/schema.graphql");
    run_export(
        SDL,
        &ExportSchemaArgs {
            out: Some(path.clone()),
        },
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "type Query {\n  ping: String!\n}\n"
    );
    let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");
}

#[test]
fn without_out_writes_to_the_writer() {
    let mut buf = Vec::new();
    run_export_to(SDL, &mut buf).unwrap();
    assert_eq!(
        String::from_utf8(buf).unwrap(),
        "type Query {\n  ping: String!\n}\n"
    );
}

#[test]
fn parses_as_a_clap_subcommand() {
    use clap::Parser as _;
    #[derive(clap::Parser)]
    enum Cli {
        ExportSchema(ExportSchemaArgs),
    }
    let Cli::ExportSchema(args) =
        Cli::try_parse_from(["bin", "export-schema", "--out", "x.graphql"]).unwrap();
    assert_eq!(args.out.as_deref(), Some(std::path::Path::new("x.graphql")));
}
