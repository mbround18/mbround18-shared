//! [`McpSurface`]: the tools built from one schema's `@mcp` marks.

use std::collections::HashMap;
use std::sync::Arc;

use async_graphql_parser::types::{FieldDefinition, TypeKind};
use rmcp::model::{MetaObject, Tool, ToolAnnotations};
use serde_json::{Map, Value};

use crate::error::{Problem, SurfaceError};
use crate::input::{InputOptions, arguments_schema};
use crate::sdl::{Index, is_list, is_required, mark, named, snake_case, upload_paths};
use crate::selection::default_selection;

/// The `_meta` key spec 033 reads a tool's scopes from.
pub const SCOPES_META_KEY: &str = "io.mbround18/scopes";

const MAX_WRITES: usize = 200;

/// Which root type a tool's field is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// A query field: read-only.
    Query,
    /// A mutation field.
    Mutation,
}

impl Operation {
    /// `query` or `mutation`.
    #[must_use]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Mutation => "mutation",
        }
    }
}

/// The JSON shape an argument takes, for the checks made before a call runs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Shape {
    /// `Int`.
    Int,
    /// `Float`.
    Float,
    /// `String` or `ID`.
    Text,
    /// `Boolean`.
    Boolean,
    /// An enum, with its values.
    Enum(Vec<String>),
    /// An input object.
    Object,
    /// A list.
    List,
    /// A custom scalar: anything.
    Any,
}

/// One argument of a tool's field.
#[derive(Debug, Clone)]
pub struct ArgSpec {
    /// The argument's name.
    pub name: String,
    /// Its GraphQL type, as written in a variable declaration (`[String!]`, `Int!`).
    pub graphql_type: String,
    /// Non-null with no default.
    pub required: bool,
    /// Non-null (a JSON `null` is refused).
    pub non_null: bool,
    /// The top-level JSON shape.
    pub shape: Shape,
}

/// One tool, built from one marked field.
#[derive(Debug, Clone)]
pub struct GraphQlTool {
    /// The tool name: the field name in snake case.
    pub name: String,
    /// The GraphQL field name.
    pub field: String,
    /// Query or mutation.
    pub operation: Operation,
    /// The field's description, with the `writes` and selection notes.
    pub description: String,
    /// The input schema.
    pub input_schema: Map<String, Value>,
    /// The scope the mark names.
    pub scope: String,
    /// What a mutation writes, from the mark.
    pub writes: Option<String>,
    /// The default selection, inside the braces; empty for scalar results.
    pub selection: String,
    /// The arguments.
    pub arguments: Vec<ArgSpec>,
    /// The field returns a list.
    pub returns_list: bool,
}

impl GraphQlTool {
    /// The rmcp tool: annotations, and the scope in `_meta` under [`SCOPES_META_KEY`].
    #[must_use]
    pub fn to_rmcp(&self) -> Tool {
        let annotations = ToolAnnotations::with_title(self.field.clone())
            .read_only(self.operation == Operation::Query);
        let mut meta = MetaObject::new();
        meta.insert(
            SCOPES_META_KEY.into(),
            Value::Array(vec![Value::String(self.scope.clone())]),
        );
        Tool::new(
            self.name.clone(),
            self.description.clone(),
            Arc::new(self.input_schema.clone()),
        )
        .with_annotations(annotations)
        .with_meta(meta)
    }
}

/// The tools from one schema.
#[derive(Debug, Clone, Default)]
pub struct McpSurface {
    tools: Vec<GraphQlTool>,
}

impl McpSurface {
    /// Build from SDL with the default options.
    ///
    /// # Errors
    /// The SDL does not parse, or a mark is invalid ([`SurfaceError::Invalid`] lists them all).
    pub fn from_sdl(sdl: &str) -> Result<Self, SurfaceError> {
        Self::builder().from_sdl(sdl)
    }

    /// Build from an async-graphql schema (its `sdl()`).
    ///
    /// # Errors
    /// As [`from_sdl`](Self::from_sdl).
    #[cfg(feature = "async-graphql")]
    pub fn from_schema<Q, M, S>(
        schema: &async_graphql::Schema<Q, M, S>,
    ) -> Result<Self, SurfaceError>
    where
        Q: async_graphql::ObjectType + 'static,
        M: async_graphql::ObjectType + 'static,
        S: async_graphql::SubscriptionType + 'static,
    {
        Self::from_sdl(&schema.sdl())
    }

    /// Options: custom scalar schemas and the input depth.
    #[must_use]
    pub fn builder() -> SurfaceBuilder {
        SurfaceBuilder {
            scalars: HashMap::new(),
            max_input_depth: 5,
        }
    }

    /// The tools: queries first, then mutations, each in SDL order.
    #[must_use]
    pub fn tools(&self) -> &[GraphQlTool] {
        &self.tools
    }

    /// A tool by name.
    #[must_use]
    pub fn tool(&self, name: &str) -> Option<&GraphQlTool> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// The rmcp tools, in order.
    #[must_use]
    pub fn rmcp_tools(&self) -> Vec<Tool> {
        self.tools.iter().map(GraphQlTool::to_rmcp).collect()
    }
}

/// Options for building a surface.
#[derive(Debug, Clone)]
pub struct SurfaceBuilder {
    scalars: HashMap<String, Value>,
    max_input_depth: usize,
}

impl SurfaceBuilder {
    /// Describe a custom scalar with this JSON Schema instead of a plain string.
    #[must_use]
    pub fn scalar(mut self, name: impl Into<String>, schema: Value) -> Self {
        self.scalars.insert(name.into(), schema);
        self
    }

    /// How deep input objects are described (default 5).
    #[must_use]
    pub const fn max_input_depth(mut self, depth: usize) -> Self {
        self.max_input_depth = depth;
        self
    }

    /// Build from SDL.
    ///
    /// # Errors
    /// See [`McpSurface::from_sdl`].
    pub fn from_sdl(self, sdl: &str) -> Result<McpSurface, SurfaceError> {
        let index = Index::parse(sdl)?;
        let mut problems = Vec::new();
        let mut tools: Vec<GraphQlTool> = Vec::new();
        let opts = InputOptions {
            scalars: &self.scalars,
            max_depth: self.max_input_depth,
        };
        let roots = [
            (index.query.clone(), Some(Operation::Query)),
            (index.mutation.clone(), Some(Operation::Mutation)),
            (index.subscription.clone(), None),
        ];
        for (root, op) in &roots {
            let Some(root) = root else { continue };
            for field in index.fields(root).iter().map(|f| &f.node) {
                let Some(m) = mark(field) else { continue };
                let at = format!("{root}.{}", field.name.node);
                let Some(op) = op else {
                    problems.push(Problem::Subscription { field: at });
                    continue;
                };
                if let Some(tool) = build_tool(&index, &opts, field, *op, m, &at, &mut problems) {
                    if let Some(first) = tools.iter().find(|t| t.name == tool.name) {
                        let first_at =
                            format!("{}.{}", root_name(&index, first.operation), first.field);
                        problems.push(Problem::DuplicateName {
                            name: tool.name.clone(),
                            first: first_at,
                            second: at,
                        });
                        continue;
                    }
                    tools.push(tool);
                }
            }
        }
        let root_names: Vec<&String> = roots.iter().filter_map(|(r, _)| r.as_ref()).collect();
        for ty in index.object_names() {
            if root_names.iter().any(|r| r.as_str() == ty) {
                continue;
            }
            for field in index.fields(ty).iter().map(|f| &f.node) {
                if mark(field).is_some() {
                    problems.push(Problem::NotRoot {
                        field: format!("{ty}.{}", field.name.node),
                    });
                }
            }
        }
        if problems.is_empty() {
            Ok(McpSurface { tools })
        } else {
            problems.sort();
            Err(SurfaceError::Invalid(problems))
        }
    }
}

fn root_name(index: &Index, op: Operation) -> String {
    match op {
        Operation::Query => index.query.clone(),
        Operation::Mutation => index.mutation.clone(),
    }
    .unwrap_or_default()
}

fn valid_scope(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b":_.-".contains(&b))
}

fn build_tool(
    index: &Index,
    opts: &InputOptions<'_>,
    field: &FieldDefinition,
    op: Operation,
    m: crate::sdl::Mark,
    at: &str,
    problems: &mut Vec<Problem>,
) -> Option<GraphQlTool> {
    let before = problems.len();
    let scope = m.scope.filter(|s| valid_scope(s));
    if scope.is_none() {
        problems.push(Problem::MissingScope {
            field: at.to_owned(),
        });
    }
    if let Some(w) = &m.writes {
        if op == Operation::Query {
            problems.push(Problem::WritesOnQuery {
                field: at.to_owned(),
            });
        } else if w.chars().count() > MAX_WRITES {
            problems.push(Problem::WritesTooLong {
                field: at.to_owned(),
            });
        }
    }
    for path in upload_paths(index, &field.arguments) {
        problems.push(Problem::Upload {
            field: at.to_owned(),
            argument: path,
        });
    }
    let return_type = named(&field.ty.node);
    let mut unknown: Vec<&str> = vec![return_type];
    unknown.extend(field.arguments.iter().map(|a| named(&a.node.ty.node)));
    for ty in unknown {
        if !index.knows(ty) && ty != crate::sdl::UPLOAD {
            problems.push(Problem::UnknownType {
                field: at.to_owned(),
                type_name: ty.to_owned(),
            });
        }
    }
    if problems.len() > before {
        return None;
    }
    let selection = default_selection(index, return_type);
    let mut description = field.description.as_ref().map_or_else(
        || format!("{} {}", op.keyword(), field.name.node),
        |d| d.node.trim().to_owned(),
    );
    if let Some(w) = &m.writes {
        description.push_str("\n\nWrites: ");
        description.push_str(w);
    }
    if selection.typename_only {
        description.push_str(" (returns only the type name)");
    }
    let arguments = field
        .arguments
        .iter()
        .map(|a| {
            let a = &a.node;
            ArgSpec {
                name: a.name.node.to_string(),
                graphql_type: a.ty.node.to_string(),
                required: is_required(a),
                non_null: !a.ty.node.nullable,
                shape: shape(index, &a.ty.node),
            }
        })
        .collect();
    Some(GraphQlTool {
        name: snake_case(&field.name.node),
        field: field.name.node.to_string(),
        operation: op,
        description,
        input_schema: arguments_schema(index, &field.arguments, opts),
        scope: scope.unwrap_or_default(),
        writes: m.writes,
        selection: selection.text,
        arguments,
        returns_list: is_list(&field.ty.node),
    })
}

fn shape(index: &Index, ty: &async_graphql_parser::types::Type) -> Shape {
    if is_list(ty) {
        return Shape::List;
    }
    match named(ty) {
        "Int" => Shape::Int,
        "Float" => Shape::Float,
        "String" | "ID" => Shape::Text,
        "Boolean" => Shape::Boolean,
        other => match index.get(other).map(|t| &t.kind) {
            Some(TypeKind::Enum(e)) => Shape::Enum(
                e.values
                    .iter()
                    .map(|v| v.node.value.node.to_string())
                    .collect(),
            ),
            Some(TypeKind::InputObject(_)) => Shape::Object,
            _ => Shape::Any,
        },
    }
}
