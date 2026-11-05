//! Contract tests for `contracts/clap-args.md`. Parsing uses `try_parse_from`; files go through
//! `MemFs`; the process environment is never touched.
#![cfg(feature = "clap")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use clap::{CommandFactory as _, Parser};
use mbr_config::args::{DatabaseArgs, ListenArgs, OtelArgs, StaticDirArgs, TlsArgs};
use mbr_config::types::{LogFormat, OtlpProtocol};
use mbr_config::{ConfigError, MemFs};
use secrecy::ExposeSecret as _;

#[derive(Parser, Debug, serde::Serialize)]
#[command(name = "svc")]
struct Cli {
    #[command(flatten)]
    listen: ListenArgs,
    #[command(flatten)]
    static_dir: StaticDirArgs,
    #[command(flatten)]
    otel: OtelArgs,
    #[command(flatten)]
    database: DatabaseArgs,
    #[command(flatten)]
    tls: TlsArgs,
}

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(std::iter::once("svc").chain(args.iter().copied())).unwrap()
}

// ---- listen / static ------------------------------------------------------------------------

#[test]
fn listen_defaults_and_flags() {
    assert_eq!(parse(&["--port", "8081"]).listen.socket_addr().port(), 8081);
    assert_eq!(parse(&[]).listen.socket_addr().to_string(), "0.0.0.0:8080");
    assert_eq!(
        parse(&["--host", "::1"]).listen.socket_addr().to_string(),
        "[::1]:8080"
    );
    let config = parse(&["--host", "127.0.0.1", "--port", "1"])
        .listen
        .into_config();
    assert_eq!(config.addr.to_string(), "127.0.0.1:1");
}

#[test]
fn static_dir_resolves_through_file_reader() {
    let args = parse(&["--static-dir", "./dist"]).static_dir;
    let err = args.resolve(&MemFs::new()).unwrap_err();
    match err {
        ConfigError::Invalid { field, reason } => {
            assert_eq!(field, "static_dir");
            assert!(reason.contains("dist/index.html"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    let fs = MemFs::new().with("./dist/index.html", "<html>");
    assert_eq!(args.resolve(&fs).unwrap().dir.to_str().unwrap(), "./dist");
    assert_eq!(parse(&[]).static_dir.dir().to_str().unwrap(), "./dist");
}

// ---- database -------------------------------------------------------------------------------

#[test]
fn database_url_from_file() {
    let fs = MemFs::new().with("/run/secrets/dsn", "postgres://u:p@h/db\n");
    let cfg = parse(&["--database-url-file", "/run/secrets/dsn"])
        .database
        .into_config_with(&fs)
        .unwrap();
    assert_eq!(cfg.url.expose_secret(), "postgres://u:p@h/db");
    assert_eq!(cfg.max_connections, 10);
    assert_eq!(cfg.min_connections, 0);
    assert_eq!(cfg.acquire_timeout, Duration::from_secs(5));
    assert!(cfg.owner_url.is_none());
}

#[test]
fn database_url_flag_wins_over_file() {
    let args = parse(&[
        "--database-url",
        "postgres://flag",
        "--database-url-file",
        "/nope",
    ])
    .database;
    assert_eq!(args.url().unwrap().expose_secret(), "postgres://flag");
}

#[test]
fn database_url_missing() {
    match parse(&[]).database.url().unwrap_err() {
        ConfigError::Missing { name } => assert_eq!(name, "DATABASE_URL"),
        other => panic!("{other:?}"),
    }
    assert!(parse(&[]).database.owner_url().unwrap().is_none());
}

#[test]
fn database_pool_flags_and_validation() {
    let cfg = parse(&[
        "--database-url",
        "postgres://x",
        "--database-max-connections",
        "20",
        "--database-min-connections",
        "2",
        "--database-acquire-timeout",
        "500ms",
        "--database-idle-timeout",
        "2m",
        "--database-app-role",
        "app",
    ])
    .database
    .into_config()
    .unwrap();
    assert_eq!((cfg.max_connections, cfg.min_connections), (20, 2));
    assert_eq!(cfg.acquire_timeout, Duration::from_millis(500));
    assert_eq!(cfg.idle_timeout, Some(Duration::from_secs(120)));
    assert_eq!(cfg.app_role.as_deref(), Some("app"));

    let err = parse(&[
        "--database-url",
        "x",
        "--database-min-connections",
        "20",
        "--database-max-connections",
        "5",
    ])
    .database
    .into_config()
    .unwrap_err();
    assert_eq!(err.code(), "invalid");
}

#[test]
fn database_debug_is_redacted() {
    let args = parse(&["--database-url", "postgres://u:p@h/db"]).database;
    let debug = format!("{args:?}");
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(!debug.contains("postgres://"), "{debug}");
}

// ---- tls ------------------------------------------------------------------------------------

#[test]
fn tls_key_requires_cert() {
    assert!(Cli::try_parse_from(["svc", "--tls-key", "k"]).is_err());
}

#[test]
fn tls_both_or_none() {
    let tls = parse(&["--tls-cert", "c", "--tls-key", "k"]).tls;
    assert!(tls.enabled());
    let cfg = tls.into_config().unwrap().unwrap();
    assert_eq!(cfg.cert.to_str().unwrap(), "c");
    assert_eq!(cfg.proxy_protocol_trusted.len(), 0);

    let tls = parse(&[]).tls;
    assert!(!tls.enabled());
    assert!(tls.into_config().unwrap().is_none());

    let err = parse(&["--tls-redirect-port", "80"])
        .tls
        .into_config()
        .unwrap_err();
    assert_eq!(err.code(), "invalid");
}

#[test]
fn tls_proxy_protocol_list() {
    let tls = parse(&["--proxy-protocol-trusted", "10.0.0.0/8,192.168.0.0/16"]).tls;
    assert_eq!(tls.proxy_protocol_trusted.len(), 2);
    assert_eq!(tls.proxy_protocol_trusted[0].to_string(), "10.0.0.0/8");
}

// ---- otel -----------------------------------------------------------------------------------

#[test]
fn otel_flags() {
    let cfg = parse(&[
        "--otel-protocol",
        "http/protobuf",
        "--log-format",
        "json",
        "--otel-endpoint",
        "http://c:4318",
    ])
    .otel
    .into_config();
    assert_eq!(cfg.protocol, OtlpProtocol::HttpProtobuf);
    assert_eq!(cfg.log_format, LogFormat::Json);
    assert_eq!(cfg.endpoint.as_deref(), Some("http://c:4318"));
    let cfg = parse(&[]).otel.into_config();
    assert_eq!(cfg.protocol, OtlpProtocol::Grpc);
    assert_eq!(cfg.log_format, LogFormat::Text);
    assert!(cfg.endpoint.is_none());
}

// ---- help -----------------------------------------------------------------------------------

#[test]
fn help_has_no_secret_values() {
    let help = Cli::command().render_long_help().to_string();
    // clap renders `[env: NAME=]` for unset vars; `hide_env_values` drops the `=value` part.
    for needle in [
        "[env: DATABASE_URL]",
        "[env: PORT",
        "[env: STATIC_DIR",
        "[env: OTEL_EXPORTER_OTLP_ENDPOINT",
    ] {
        assert!(help.contains(needle), "missing {needle}\n{help}");
    }
    assert!(
        !help.contains("[env: DATABASE_URL_BASE64"),
        "hidden arg leaked\n{help}"
    );
    let positions: Vec<usize> = [
        "Listen:",
        "Static files:",
        "Telemetry:",
        "Database:",
        "TLS:",
    ]
    .iter()
    .map(|h| help.find(h).expect(h))
    .collect();
    assert!(
        positions.windows(2).all(|w| w[0] < w[1]),
        "{positions:?}\n{help}"
    );
    assert!(!help.contains("postgres://"), "{help}");
    assert!(!help.contains("[env: DATABASE_URL="), "{help}");
}

#[test]
fn env_names_match_contract() {
    let cmd = Cli::command();
    let env_of = |id: &str| {
        cmd.get_arguments()
            .find(|a| a.get_id() == id)
            .unwrap_or_else(|| panic!("no arg {id}"))
            .get_env()
            .map(|e| e.to_str().unwrap().to_owned())
    };
    assert_eq!(env_of("host").as_deref(), Some("HOST"));
    assert_eq!(env_of("port").as_deref(), Some("PORT"));
    assert_eq!(env_of("static_dir").as_deref(), Some("STATIC_DIR"));
    assert_eq!(
        env_of("endpoint").as_deref(),
        Some("OTEL_EXPORTER_OTLP_ENDPOINT")
    );
    assert_eq!(
        env_of("protocol").as_deref(),
        Some("OTEL_EXPORTER_OTLP_PROTOCOL")
    );
    assert_eq!(env_of("service_name").as_deref(), Some("OTEL_SERVICE_NAME"));
    assert_eq!(env_of("log_format").as_deref(), Some("LOG_FORMAT"));
    assert_eq!(env_of("database_url").as_deref(), Some("DATABASE_URL"));
    assert_eq!(
        env_of("database_url_file").as_deref(),
        Some("DATABASE_URL_FILE")
    );
    assert_eq!(
        env_of("database_url_base64").as_deref(),
        Some("DATABASE_URL_BASE64")
    );
    assert_eq!(
        env_of("owner_database_url").as_deref(),
        Some("OWNER_DATABASE_URL")
    );
    assert_eq!(env_of("app_role").as_deref(), Some("DATABASE_APP_ROLE"));
    assert_eq!(
        env_of("max_connections").as_deref(),
        Some("DATABASE_MAX_CONNECTIONS")
    );
    assert_eq!(env_of("tls_cert").as_deref(), Some("TLS_CERT"));
    assert_eq!(env_of("tls_key").as_deref(), Some("TLS_KEY"));
    assert_eq!(
        env_of("tls_redirect_port").as_deref(),
        Some("TLS_REDIRECT_PORT")
    );
    assert_eq!(
        env_of("proxy_protocol_trusted").as_deref(),
        Some("PROXY_PROTOCOL_TRUSTED")
    );
}

// ---- serialisation --------------------------------------------------------------------------

#[cfg(feature = "figment")]
#[test]
fn cli_serialises_without_secrets() {
    use figment::value::Value;
    let cli = parse(&[
        "--port",
        "9002",
        "--database-url",
        "postgres://u:p@h/db",
        "--database-max-connections",
        "3",
    ]);
    let value = Value::serialize(&cli).unwrap();
    let text = format!("{value:?}");
    assert!(!text.contains("postgres://"), "{text}");
    assert!(!text.contains("database_url"), "{text}");
    let listen = value.clone().find("listen.port").unwrap();
    assert_eq!(listen.to_num().unwrap().to_u128(), Some(9002));
    assert_eq!(
        value
            .clone()
            .find("database.max_connections")
            .unwrap()
            .to_num()
            .unwrap()
            .to_u128(),
        Some(3)
    );
    assert!(value.clone().find("listen.host").is_none());
    assert!(value.find("static_dir.dir").is_none());
}
