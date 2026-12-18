//! `ComfyUI` API-format workflows with `$` placeholders.
//!
//! A placeholder is a whole JSON string value: `"$prompt"` (required), `"$negative_prompt"`,
//! `"$seed"`, `"$width"` and `"$height"`. Filling replaces that value in the *parsed* tree with
//! a typed value, so a description holding quotes, braces or `$seed` stays one string and can
//! never change the workflow's shape. `"a $prompt here"` is not a placeholder.
//!
//! Top-level entries whose key starts with `_` are metadata for the consumer, not `ComfyUI`
//! nodes: they are kept out of the filled tree and readable through [`Workflow::metadata`].

use serde_json::{Map, Value};

use crate::sha256_fingerprint;

/// The node class `ComfyUI` saves pictures with.
pub const SAVE_IMAGE: &str = "SaveImage";

/// A value the workflow can take from a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Placeholder {
    /// `"$prompt"`, filled with a string. Required.
    Prompt,
    /// `"$negative_prompt"`, filled with a string.
    NegativePrompt,
    /// `"$seed"`, filled with a number.
    Seed,
    /// `"$width"`, filled with a number.
    Width,
    /// `"$height"`, filled with a number.
    Height,
}

impl Placeholder {
    /// Every placeholder.
    pub const ALL: [Self; 5] = [
        Self::Prompt,
        Self::NegativePrompt,
        Self::Seed,
        Self::Width,
        Self::Height,
    ];

    /// The string value that marks it, e.g. `$prompt`.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Prompt => "$prompt",
            Self::NegativePrompt => "$negative_prompt",
            Self::Seed => "$seed",
            Self::Width => "$width",
            Self::Height => "$height",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.token() == value)
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// Why a workflow file cannot be used. Each refusal is its own variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WorkflowError {
    /// The bytes are not JSON.
    #[error("the workflow file is not JSON")]
    NotJson,
    /// JSON, but not an object of `ComfyUI` nodes.
    #[error(
        "the workflow is not in ComfyUI's API format (export it with \"Save (API Format)\"): {0}"
    )]
    NotApiFormat(String),
    /// No node value is the `"$prompt"` placeholder.
    #[error("the workflow has no \"$prompt\" placeholder")]
    NoPrompt,
    /// No `SaveImage` node and no output node named.
    #[error("the workflow has no SaveImage node; name its output node")]
    NoOutputNode,
    /// Several `SaveImage` nodes and no output node named.
    #[error("the workflow has several SaveImage nodes; name the one to use")]
    SeveralOutputNodes,
    /// The named output node does not exist.
    #[error("the workflow has no node {0:?}")]
    UnknownOutputNode(String),
}

/// A loaded workflow, ready to fill. Load it once at start-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    nodes: Map<String, Value>,
    metadata: Map<String, Value>,
    fingerprint: String,
    output_node: String,
    present: [bool; 5],
}

/// The values a filled workflow takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill<'a> {
    /// For `$prompt`.
    pub prompt: &'a str,
    /// For `$negative_prompt`.
    pub negative_prompt: &'a str,
    /// For `$seed`.
    pub seed: u64,
    /// For `$width`.
    pub width: u32,
    /// For `$height`.
    pub height: u32,
}

impl Workflow {
    /// Parses and checks an API-format workflow file. `output_node` names the node whose images
    /// are the result; without it, the one `SaveImage` node is.
    ///
    /// # Errors
    /// A [`WorkflowError`] naming what is wrong with the file.
    pub fn load(bytes: &[u8], output_node: Option<&str>) -> Result<Self, WorkflowError> {
        let value: Value = serde_json::from_slice(bytes).map_err(|_| WorkflowError::NotJson)?;
        let Value::Object(tree) = value else {
            return Err(WorkflowError::NotApiFormat("not an object of nodes".into()));
        };
        if tree.contains_key("nodes") && tree.contains_key("links") {
            return Err(WorkflowError::NotApiFormat(
                "this is the UI format, with \"nodes\" and \"links\"".into(),
            ));
        }
        let (metadata, nodes): (Map<String, Value>, Map<String, Value>) =
            tree.into_iter().partition(|(key, _)| key.starts_with('_'));
        if nodes.is_empty() {
            return Err(WorkflowError::NotApiFormat("no nodes".into()));
        }
        for (id, node) in &nodes {
            let is_node = node.as_object().is_some_and(|n| {
                n.get("class_type").is_some_and(Value::is_string)
                    && n.get("inputs").is_some_and(Value::is_object)
            });
            if !is_node {
                return Err(WorkflowError::NotApiFormat(format!(
                    "node {id:?} has no class_type and inputs"
                )));
            }
        }
        let mut present = [false; 5];
        mark(&Value::Object(nodes.clone()), &mut present);
        if !present[Placeholder::Prompt.index()] {
            return Err(WorkflowError::NoPrompt);
        }
        let output_node = match output_node {
            Some(id) if nodes.contains_key(id) => id.to_owned(),
            Some(id) => return Err(WorkflowError::UnknownOutputNode(id.to_owned())),
            None => {
                let mut saves = nodes.iter().filter(|(_, node)| {
                    node.get("class_type").and_then(Value::as_str) == Some(SAVE_IMAGE)
                });
                match (saves.next(), saves.next()) {
                    (Some((id, _)), None) => id.clone(),
                    (None, _) => return Err(WorkflowError::NoOutputNode),
                    (Some(_), Some(_)) => return Err(WorkflowError::SeveralOutputNodes),
                }
            }
        };
        Ok(Self {
            nodes,
            metadata,
            fingerprint: sha256_fingerprint(bytes),
            output_node,
            present,
        })
    }

    /// `sha256:<hex>` of the exact bytes loaded.
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The node whose images are the result.
    #[must_use]
    pub fn output_node(&self) -> &str {
        &self.output_node
    }

    /// Whether the workflow uses `placeholder` anywhere in its nodes.
    #[must_use]
    pub const fn has(&self, placeholder: Placeholder) -> bool {
        self.present[placeholder.index()]
    }

    /// The top-level `_` entries, which `ComfyUI` never sees.
    #[must_use]
    pub const fn metadata(&self) -> &Map<String, Value> {
        &self.metadata
    }

    /// The nodes with every placeholder replaced by its typed value.
    #[must_use]
    pub fn fill(&self, values: &Fill<'_>) -> Value {
        let mut tree = Value::Object(self.nodes.clone());
        replace(&mut tree, values);
        tree
    }
}

fn mark(value: &Value, present: &mut [bool; 5]) {
    match value {
        Value::String(s) => {
            if let Some(p) = Placeholder::parse(s) {
                present[p.index()] = true;
            }
        }
        Value::Array(items) => items.iter().for_each(|v| mark(v, present)),
        Value::Object(map) => map.values().for_each(|v| mark(v, present)),
        _ => {}
    }
}

fn replace(value: &mut Value, values: &Fill<'_>) {
    match value {
        Value::String(s) => {
            let Some(placeholder) = Placeholder::parse(s) else {
                return;
            };
            *value = match placeholder {
                Placeholder::Prompt => Value::String(values.prompt.to_owned()),
                Placeholder::NegativePrompt => Value::String(values.negative_prompt.to_owned()),
                Placeholder::Seed => Value::from(values.seed),
                Placeholder::Width => Value::from(values.width),
                Placeholder::Height => Value::from(values.height),
            };
        }
        Value::Array(items) => items.iter_mut().for_each(|v| replace(v, values)),
        Value::Object(map) => map.values_mut().for_each(|v| replace(v, values)),
        _ => {}
    }
}
