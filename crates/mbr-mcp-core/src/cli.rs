//! The flags every MCP server takes: `--log`, `--max-bytes`, `--read-only`.

use crate::budget::Budget;

/// What [`serve_stdio`](crate::bootstrap::serve_stdio) and tools read from the common flags.
pub trait CommonArgs {
    /// `tracing` filter, e.g. `info` or `my_server=debug`.
    fn log(&self) -> &str;
    /// `--max-bytes`, if given.
    fn max_bytes(&self) -> Option<usize>;
    /// `--read-only`.
    fn read_only(&self) -> bool;
    /// `--max-bytes` or the server's default, capped at
    /// [`MAX_MAX_BYTES`](crate::budget::MAX_MAX_BYTES) with a `warn!`.
    fn max_bytes_or(&self, defaults: ServerDefaults) -> usize {
        Budget::resolve(self.max_bytes(), defaults.max_bytes)
    }
}

/// A server's own defaults for the common flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerDefaults {
    /// Output budget when neither the flag nor the request names one.
    pub max_bytes: usize,
}

impl ServerDefaults {
    /// Defaults with this output budget.
    #[must_use]
    pub const fn new(max_bytes: usize) -> Self {
        Self { max_bytes }
    }
}

/// Defines a `clap::Args` struct with `--log`, `--max-bytes` and `--read-only`.
///
/// The struct is named `CommonCli` unless `name =` says otherwise. The flags read
/// `<PREFIX>_LOG`, `<PREFIX>_MAX_BYTES` and `<PREFIX>_READ_ONLY`, and the struct implements
/// [`CommonArgs`]. The caller needs `clap` (`derive`, `env`) as a dependency.
///
/// ```
/// mbr_mcp_core::common_cli!(prefix = "HELLO_MCP");
/// mbr_mcp_core::common_cli!(prefix = "OTHER_MCP", name = OtherCli);
///
/// #[derive(clap::Parser)]
/// struct Cli {
///     #[command(flatten)]
///     common: CommonCli,
/// }
///
/// use clap::Parser as _;
/// use mbr_mcp_core::cli::CommonArgs as _;
/// let cli = Cli::parse_from(["hello", "--read-only"]);
/// assert!(cli.common.read_only());
/// ```
#[macro_export]
macro_rules! common_cli {
    (prefix = $prefix:literal $(,)?) => {
        $crate::common_cli!(prefix = $prefix, name = CommonCli);
    };
    (prefix = $prefix:literal, name = $name:ident $(,)?) => {
        /// Flags every MCP server takes.
        #[derive(Debug, Clone, ::clap::Args)]
        pub struct $name {
            /// Log filter (`tracing` syntax); logs go to stderr.
            #[arg(long, env = concat!($prefix, "_LOG"), default_value = "info", help_heading = "MCP")]
            pub log: String,
            /// Default output budget per response, in bytes (max 400000).
            #[arg(long, env = concat!($prefix, "_MAX_BYTES"), help_heading = "MCP")]
            pub max_bytes: Option<usize>,
            /// Refuse every mutating tool.
            #[arg(
                long,
                env = concat!($prefix, "_READ_ONLY"),
                action = ::clap::ArgAction::SetTrue,
                value_parser = ::clap::builder::BoolishValueParser::new(),
                help_heading = "MCP"
            )]
            pub read_only: bool,
        }

        impl $crate::cli::CommonArgs for $name {
            fn log(&self) -> &str {
                &self.log
            }
            fn max_bytes(&self) -> Option<usize> {
                self.max_bytes
            }
            fn read_only(&self) -> bool {
                self.read_only
            }
        }
    };
}

crate::common_cli!(prefix = "MCP");
