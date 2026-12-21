# Data model: mbr-mcp-graphql

Everything is in memory and built once at start-up; nothing is stored.

## Mark (`@mcp`)

The directive on a GraphQL field definition.

| Field | Type | Rules |
|---|---|---|
| `scope` | `String!` | Required and non-empty: `[a-z0-9:_.-]{1,64}`, the same as 033's scope IDs. Missing or empty fails the build with `MissingScope { field }`. |
| `writes` | `String` | Optional and mutations only, at most 200 characters. Shown in the tool's description. On a query it fails with `WritesOnQuery { field }`. |

Allowed only on fields of the query and mutation root types:
- on a subscription field: `Subscription { field }`;
- on a non-root field: `NotRoot { field }`.

## McpSurface

The tools built from one schema.

| Field | Type | Notes |
|---|---|---|
| `tools` | `Vec<GraphQlTool>` | Ordered queries first, then mutations, each in SDL order. Unique by `name`. |

How it is built:
1. Parse the SDL.
2. Find the root types, following the `schema { query: …, mutation: … }` block if present, else
   the names `Query` and `Mutation`.
3. Collect the marked fields.
4. Validate them.
5. Build each tool.

Errors are collected, not stopped at the first. `SurfaceError::Invalid(Vec<Problem>)` lists
every problem, sorted by field.

## GraphQlTool

| Field | Type | Source |
|---|---|---|
| `name` | `String` | The snake case of the field name. |
| `field` | `String` | The GraphQL field name. |
| `operation` | `Query` or `Mutation` | The root type. |
| `description` | `String` | The field's description, else `"<Operation> <field>"`. Then the `writes` note (`"Writes: …"`), then the empty-selection note if one applies. |
| `input_schema` | JSON object | From the arguments (research R4), compacted. |
| `annotations` | `ToolAnnotations` | Queries: `read_only_hint: true`. Mutations: `read_only_hint: false`, `destructive_hint: None`. `title` is the field name. |
| `scope` | `String` | From the mark. |
| `writes` | `Option<String>` | From the mark. |
| `selection` | `String` | The default selection set (R5), empty for scalar results. |
| `arguments` | `Vec<ArgSpec>` | `{ name, graphql_type, required }`, for the pre-check and the variable declarations. |
| `returns_list` | `bool` | Decides how output is cut (R9). |

`GraphQlTool::to_rmcp()` builds an `rmcp::model::Tool`. Its `_meta` holds
`{"io.mbround18/scopes": [scope]}`, the key 033 reads.

## ToolCall (input to the executor)

| Field | Type |
|---|---|
| `tool` | `&GraphQlTool` |
| `document` | `&str`: the operation text (R6) |
| `variables` | `serde_json::Map`: only the supplied arguments |
| `parts` | `Option<&http::request::Parts>`: the HTTP request, when served over HTTP |

## ExecResult

| Field | Type |
|---|---|
| `data` | `Option<serde_json::Value>`: the `data` object |
| `errors` | `Vec<GraphQlError { message, path }>` |

How a result maps to the tool result:

| Data | Errors | Tool result |
|---|---|---|
| present | none | success: `data[field]`, cut to the budget |
| present | some | `is_error: true`: the data, then the messages |
| absent | some | `is_error: true`: the messages |

## Classification finding

| Kind | Fields |
|---|---|
| `Unclassified` | `type_name`, `field` |
| `MarkedSubscription` | `field` |
| `UploadArgument` | `type_name`, `field`, `argument` (its dotted path when inside an input object) |
| `NotExposedButMarked` | `type_name`, `field`: listed as not exposed and also marked |
| `UnknownNotExposed` | `name`: a `not_exposed` entry that names no root field (a stale list) |

## State and lifecycle

There is none at run time. The surface is immutable once built, and `GraphQlToolServer` is
`Clone` (`Arc` inside). Every MCP session gets a clone, so the factory is
`move || server.clone()`.
