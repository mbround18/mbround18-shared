//! The tool list: one tool per visible leaf subcommand.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use clap::{Command, CommandFactory};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::Value;

use crate::schema::{ArgSpec, JsonObject, to_json};
use crate::server::Mode;
use crate::{Error, Result};

/// Children that mark the subtree holding [`McpArgs`](crate::McpArgs).
const MCP_CHILDREN: [&str; 3] = ["install", "serve", "uninstall"];

/// What a tool does, for clients and for the server's own guards.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent MCP hints, mirroring ToolAnnotations"
)]
pub struct Annotations {
    /// Changes nothing. Only these tools are listed under `--read-only`.
    pub read_only: bool,
    /// May destroy data.
    pub destructive: bool,
    /// Repeating a call has no further effect.
    pub idempotent: bool,
    /// Calls must pass `confirm: true` (set by [`Annotations::destructive`]).
    pub confirm: bool,
}

impl Annotations {
    /// `readOnlyHint: true`.
    #[must_use]
    pub const fn read_only() -> Self {
        Self {
            read_only: true,
            destructive: false,
            idempotent: false,
            confirm: false,
        }
    }

    /// `destructiveHint: true`, and calls need `confirm: true`.
    #[must_use]
    pub const fn destructive() -> Self {
        Self {
            read_only: false,
            destructive: true,
            idempotent: false,
            confirm: true,
        }
    }

    /// `idempotentHint: true`.
    #[must_use]
    pub const fn idempotent() -> Self {
        Self {
            read_only: false,
            destructive: false,
            idempotent: true,
            confirm: false,
        }
    }

    /// Drops the `confirm: true` requirement.
    #[must_use]
    pub const fn without_confirm(mut self) -> Self {
        self.confirm = false;
        self
    }

    fn to_rmcp(self) -> ToolAnnotations {
        let mut a = ToolAnnotations::new();
        a.read_only_hint = Some(self.read_only);
        a.destructive_hint = Some(self.destructive);
        if self.idempotent {
            a.idempotent_hint = Some(true);
        }
        a
    }
}

/// One tool: a leaf subcommand and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    /// The tool name: the path joined with `_`, `-` replaced by `_`.
    pub name: String,
    /// Subcommand names from the root, e.g. `["db", "migrate"]`.
    pub path: Vec<String>,
    /// The leaf's about (or its parent's).
    pub about: Option<String>,
    /// Arguments along the path, root globals first.
    pub args: Vec<ArgSpec>,
    /// From [`Bridge::annotate`].
    pub annotations: Option<Annotations>,
    /// The binary name clap reports, `argv[0]`.
    pub bin: String,
}

impl ToolSpec {
    /// Annotated read-only.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.annotations.is_some_and(|a| a.read_only)
    }

    /// Calls must carry `confirm: true`.
    #[must_use]
    pub fn needs_confirm(&self) -> bool {
        self.annotations.is_some_and(|a| a.confirm)
    }

    /// The `inputSchema`, with `confirm` for tools that need it.
    #[must_use]
    pub fn input_schema(&self) -> JsonObject {
        let mut schema = to_json(&self.args);
        if self.needs_confirm()
            && let Some(Value::Object(props)) = schema.get_mut("properties")
        {
            props.insert(
                "confirm".into(),
                serde_json::json!({
                    "type": "boolean",
                    "description": "Must be true; this tool is destructive",
                }),
            );
        }
        schema
    }

    /// The MCP `Tool`.
    #[must_use]
    pub fn tool(&self) -> Tool {
        let mut tool = Tool::new(
            self.name.clone(),
            self.about.clone().unwrap_or_default(),
            Arc::new(self.input_schema()),
        );
        if let Some(a) = self.annotations {
            tool = tool.with_annotations(a.to_rmcp());
        }
        tool
    }
}

/// A clap CLI's tool list, built from `C::command()`.
pub struct Bridge<C> {
    tools: BTreeMap<String, ToolSpec>,
    mcp_path: Vec<String>,
    bin: String,
    version: Option<String>,
    about: Option<String>,
    mode: Mode,
    cli: PhantomData<fn() -> C>,
}

impl<C> std::fmt::Debug for Bridge<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge")
            .field("tools", &self.tools.keys())
            .field("mcp_path", &self.mcp_path)
            .field("bin", &self.bin)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl<C: CommandFactory> Bridge<C> {
    /// Walks `C::command()` into tools: every visible leaf outside the `mcp` subtree.
    ///
    /// # Errors
    ///
    /// [`Error::Collision`] when two paths give the same tool name.
    pub fn new() -> Result<Self> {
        Self::from_command(C::command())
    }
}

impl<C> Bridge<C> {
    /// As [`Bridge::new`], from an explicit command. Calls to such a bridge parse with `C`,
    /// so `C::command()` must describe the same CLI; `Bridge::<()>` is fine for inspecting
    /// tools without serving them.
    ///
    /// # Errors
    ///
    /// [`Error::Collision`] when two paths give the same tool name.
    pub fn from_command(mut cmd: Command) -> Result<Self> {
        cmd.build();
        let bin = cmd.get_name().to_owned();
        let mut walk = Walk {
            bin: bin.clone(),
            tools: BTreeMap::new(),
            mcp_path: None,
        };
        walk.visit(&cmd, &mut Vec::new(), &mut Vec::new(), None)?;
        Ok(Self {
            tools: walk.tools,
            mcp_path: walk.mcp_path.unwrap_or_else(|| vec!["mcp".to_owned()]),
            version: cmd.get_version().map(str::to_owned),
            about: cmd.get_about().map(ToString::to_string),
            bin,
            mode: Mode::default(),
            cli: PhantomData,
        })
    }
}

impl<C> Bridge<C> {
    /// Sets annotations on the tool at `path`: a space-separated path (`"db migrate"`) or a
    /// tool name (`"db_migrate"`).
    ///
    /// # Errors
    ///
    /// [`Error::UnknownPath`] when no tool matches.
    pub fn annotate(mut self, path: &str, annotations: Annotations) -> Result<Self> {
        let name = tool_name(path.split_whitespace());
        let spec = self
            .tools
            .get_mut(&name)
            .ok_or_else(|| Error::UnknownPath(path.to_owned()))?;
        spec.annotations = Some(annotations);
        Ok(self)
    }

    /// How calls run: in this process (default) or as a child process.
    #[must_use]
    pub const fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// The tools, by name.
    #[must_use]
    pub const fn tools(&self) -> &BTreeMap<String, ToolSpec> {
        &self.tools
    }

    /// The tool called `name`.
    #[must_use]
    pub fn tool(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.get(name)
    }

    /// The path of the subcommand holding `McpArgs` (`["mcp"]` if none was found).
    #[must_use]
    pub fn mcp_path(&self) -> &[String] {
        &self.mcp_path
    }

    /// The binary name.
    #[must_use]
    pub fn bin(&self) -> &str {
        &self.bin
    }

    /// The root command's version.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// The root command's about.
    #[must_use]
    pub fn about(&self) -> Option<&str> {
        self.about.as_deref()
    }

    /// The call mode.
    #[must_use]
    pub const fn call_mode(&self) -> Mode {
        self.mode
    }
}

/// `["db", "migrate"]` → `db_migrate`; `-` becomes `_`.
fn tool_name<'a>(path: impl IntoIterator<Item = &'a str>) -> String {
    path.into_iter()
        .map(|p| p.replace('-', "_"))
        .collect::<Vec<_>>()
        .join("_")
}

struct Walk {
    bin: String,
    tools: BTreeMap<String, ToolSpec>,
    mcp_path: Option<Vec<String>>,
}

impl Walk {
    fn visit(
        &mut self,
        cmd: &Command,
        path: &mut Vec<String>,
        args: &mut Vec<ArgSpec>,
        parent_about: Option<String>,
    ) -> Result<()> {
        let level = path.len();
        let before = args.len();
        for arg in cmd.get_arguments() {
            if args.iter().any(|a| a.id == arg.get_id().as_str()) {
                continue; // a propagated global, already taken from its defining level
            }
            if let Some(spec) = ArgSpec::from_arg(arg, level) {
                args.push(spec);
            }
        }
        let about = cmd
            .get_long_about()
            .or_else(|| cmd.get_about())
            .map(|a| a.to_string().trim().to_owned())
            .filter(|a| !a.is_empty());
        let children: Vec<&Command> = cmd
            .get_subcommands()
            .filter(|c| !c.is_hide_set() && !is_help_subcommand(cmd, c))
            .collect();
        let has_children = cmd.get_subcommands().any(|c| !is_help_subcommand(cmd, c));
        if level > 0 && !has_children {
            self.add_leaf(path, args, about.clone().or(parent_about))?;
        }
        for child in children {
            path.push(child.get_name().to_owned());
            if is_mcp_subtree(child) {
                self.mcp_path.get_or_insert_with(|| path.clone());
            } else {
                self.visit(child, path, args, about.clone())?;
            }
            path.pop();
        }
        args.truncate(before);
        Ok(())
    }

    fn add_leaf(&mut self, path: &[String], args: &[ArgSpec], about: Option<String>) -> Result<()> {
        let name = tool_name(path.iter().map(String::as_str));
        if let Some(existing) = self.tools.get(&name) {
            return Err(Error::Collision {
                name,
                a: existing.path.join(" "),
                b: path.join(" "),
            });
        }
        self.tools.insert(
            name.clone(),
            ToolSpec {
                name,
                path: path.to_vec(),
                about,
                args: args.to_vec(),
                annotations: None,
                bin: self.bin.clone(),
            },
        );
        Ok(())
    }
}

/// clap's generated `help` subcommand (added by `build()` to commands with subcommands).
fn is_help_subcommand(parent: &Command, child: &Command) -> bool {
    child.get_name() == "help" && !parent.is_disable_help_subcommand_set()
}

fn is_mcp_subtree(cmd: &Command) -> bool {
    let mut names: Vec<&str> = cmd
        .get_subcommands()
        .filter(|c| !is_help_subcommand(cmd, c))
        .map(Command::get_name)
        .collect();
    names.sort_unstable();
    names == MCP_CHILDREN
}
