use serde::{Deserialize, Serialize};

use crate::{Result, TenancyError};

/// A member's role in a tenant (FR-701). Product names ("scanner") map onto these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum Role {
    /// Reads.
    Viewer,
    /// Reads, captures and edits.
    Member,
    /// Everything, including bulk export and delete.
    Owner,
}

/// Something a member wants to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum Action {
    /// See records.
    Read,
    /// Record new encounters.
    Capture,
    /// Change records.
    Edit,
    /// Export everything, or one person's data.
    BulkExport,
    /// Delete in bulk, delete a person's data, purge.
    BulkDelete,
    /// Manage members and settings.
    Admin,
}

/// Whether `role` may perform `action`.
///
/// # Errors
/// [`TenancyError::Forbidden`] when it may not.
pub fn authorize(role: Role, action: Action) -> Result<()> {
    let ok = match action {
        Action::Read => true,
        Action::Capture | Action::Edit => role >= Role::Member,
        Action::BulkExport | Action::BulkDelete | Action::Admin => role == Role::Owner,
    };
    if ok {
        Ok(())
    } else {
        Err(TenancyError::Forbidden { role, action })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_reads_member_captures_owner_does_everything() {
        use Action::*;
        let all = [Read, Capture, Edit, BulkExport, BulkDelete, Admin];
        let allowed = |r| all.iter().filter(|a| authorize(r, **a).is_ok()).count();
        assert_eq!(allowed(Role::Viewer), 1);
        assert_eq!(allowed(Role::Member), 3);
        assert_eq!(allowed(Role::Owner), 6);
        assert!(matches!(
            authorize(Role::Member, BulkDelete),
            Err(TenancyError::Forbidden {
                role: Role::Member,
                action: BulkDelete
            })
        ));
    }
}
