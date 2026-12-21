//! Tool scope declarations in `_meta` (research R13).

use std::collections::BTreeMap;
use std::sync::Arc;

use rmcp::model::{MetaObject, Tool};
use serde_json::{Value, json};

use crate::error::{AuthzError, Result};
use crate::model::GrantIdentity;
use crate::scopes::{ScopeCatalog, ScopeSet};

/// `_meta` key holding the scopes a tool needs (an array of scope IDs).
pub const SCOPES_KEY: &str = "io.mbround18/scopes";
/// `_meta` key marking a tool anyone may call (`true`).
pub const PUBLIC_KEY: &str = "io.mbround18/public";

/// `_meta` for a tool that needs these scopes:
/// `#[tool(description = "…", meta = mcp_scopes(["lore:write"]))]`.
pub fn mcp_scopes<I, S>(scopes: I) -> MetaObject
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let list: Vec<String> = scopes.into_iter().map(Into::into).collect();
    let mut meta = MetaObject::new();
    meta.insert(SCOPES_KEY.to_owned(), json!(list));
    meta
}

/// `_meta` for a tool anyone may call, signed in or not: `#[tool(meta = mcp_public())]`.
#[must_use]
pub fn mcp_public() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert(PUBLIC_KEY.to_owned(), Value::Bool(true));
    meta
}

/// A server whose tools are known without running it.
pub trait ToolCatalog {
    /// Every tool, with its `_meta`.
    fn tools() -> Vec<Tool>;
}

/// Implement [`ToolCatalog`] from the `#[tool_router]` router: `tool_catalog!(MyServer);`.
#[macro_export]
macro_rules! tool_catalog {
    ($server:ty) => {
        impl $crate::mcp::ToolCatalog for $server {
            fn tools() -> ::std::vec::Vec<::rmcp::model::Tool> {
                <$server>::tool_router().list_all()
            }
        }
    };
}

/// What a tool needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolRule {
    /// Anyone may call it.
    Public,
    /// The caller needs every one of these.
    Requires(ScopeSet),
}

/// Each tool's rule, checked against the scope catalogue.
#[derive(Debug, Clone)]
pub struct ToolScopes {
    rules: BTreeMap<String, ToolRule>,
    catalog: Arc<ScopeCatalog>,
}

impl ToolScopes {
    /// Read each tool's `_meta`. A tool with neither key, both, an empty list, or a scope the
    /// catalogue doesn't declare is a configuration error naming the tool.
    ///
    /// # Errors
    /// [`AuthzError::Config`].
    pub fn from_tools(tools: &[Tool], catalog: &Arc<ScopeCatalog>) -> Result<Self> {
        let mut rules = BTreeMap::new();
        for tool in tools {
            let name = tool.name.to_string();
            let meta = tool.meta.as_ref();
            let scopes = meta.and_then(|m| m.get(SCOPES_KEY));
            let public = meta.and_then(|m| m.get(PUBLIC_KEY));
            let rule = match (scopes, public) {
                (Some(_), Some(_)) => {
                    return Err(AuthzError::Config(format!(
                        "tool {name} declares both {SCOPES_KEY} and {PUBLIC_KEY}"
                    )));
                }
                (None, Some(Value::Bool(true))) => ToolRule::Public,
                (None, Some(_)) => {
                    return Err(AuthzError::Config(format!(
                        "tool {name}: {PUBLIC_KEY} must be true"
                    )));
                }
                (None, None) => {
                    return Err(AuthzError::Config(format!(
                        "tool {name} declares no scope: add meta = mcp_scopes([..]) or mcp_public()"
                    )));
                }
                (Some(list), None) => {
                    let ids: Vec<&str> = list
                        .as_array()
                        .map_or_default(|a| a.iter().filter_map(Value::as_str).collect());
                    if ids.is_empty() || list.as_array().is_some_and(|a| a.len() != ids.len()) {
                        return Err(AuthzError::Config(format!(
                            "tool {name}: {SCOPES_KEY} must be a non-empty array of scope IDs"
                        )));
                    }
                    for id in &ids {
                        if !catalog.contains(id) {
                            return Err(AuthzError::Config(format!(
                                "tool {name} needs scope {id}, which the authorization server does not declare"
                            )));
                        }
                    }
                    ToolRule::Requires(ids.into_iter().collect())
                }
            };
            rules.insert(name, rule);
        }
        Ok(Self {
            rules,
            catalog: Arc::clone(catalog),
        })
    }

    /// The rule for `tool`.
    #[must_use]
    pub fn rule(&self, tool: &str) -> Option<&ToolRule> {
        self.rules.get(tool)
    }

    /// Every scope some tool needs.
    #[must_use]
    pub fn scopes(&self) -> ScopeSet {
        self.rules
            .values()
            .filter_map(|r| match r {
                ToolRule::Requires(s) => Some(s.iter().map(str::to_owned).collect::<Vec<_>>()),
                ToolRule::Public => None,
            })
            .flatten()
            .collect()
    }

    /// `Ok` when `who` may call `tool`; otherwise the scopes it needs. Unknown tools are refused
    /// (fail closed); a caller with no identity may call only public tools.
    ///
    /// # Errors
    /// The scopes the tool needs (empty for an unknown tool).
    pub fn check(
        &self,
        tool: &str,
        who: Option<&GrantIdentity>,
    ) -> std::result::Result<(), ScopeSet> {
        match self.rules.get(tool) {
            None => Err(ScopeSet::new()),
            Some(ToolRule::Public) => Ok(()),
            Some(ToolRule::Requires(needed)) => match who {
                Some(who) if self.catalog.allows(&who.scopes, needed) => Ok(()),
                _ => Err(needed.clone()),
            },
        }
    }
}
