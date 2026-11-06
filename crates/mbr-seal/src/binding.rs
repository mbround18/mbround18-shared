//! [`RecordBinding`]: what a sealed blob is tied to.

/// The row a blob belongs to. Every field is authenticated; change one and `open` fails.
///
/// `tenant: None` and `tenant: Some("")` are different bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RecordBinding<'a> {
    /// Table or collection name.
    pub table: &'a str,
    /// Primary key, rendered as text.
    pub id: &'a str,
    /// Tenant the row belongs to, when the schema is multi-tenant.
    pub tenant: Option<&'a str>,
    /// Version of the plaintext's own schema, so a decoder upgrade cannot be confused with an
    /// old row.
    pub schema_version: u32,
}

/// Domain-separation prefix of the canonical encoding.
const PREFIX: &[u8] = b"mbr-seal-binding/1";

impl RecordBinding<'_> {
    /// The canonical byte encoding used as the base of both AADs:
    /// `"mbr-seal-binding/1" || len(table) u32 BE || table || len(id) || id ||
    /// tenant_present u8 [|| len(tenant) || tenant] || schema_version u32 BE`.
    #[must_use]
    pub fn canonical(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            PREFIX.len()
                + 4
                + self.table.len()
                + 4
                + self.id.len()
                + 1
                + self.tenant.map_or(0, |t| 4 + t.len())
                + 4,
        );
        out.extend_from_slice(PREFIX);
        push_field(&mut out, self.table);
        push_field(&mut out, self.id);
        match self.tenant {
            Some(tenant) => {
                out.push(0x01);
                push_field(&mut out, tenant);
            }
            None => out.push(0x00),
        }
        out.extend_from_slice(&self.schema_version.to_be_bytes());
        out
    }
}

fn push_field(out: &mut Vec<u8>, field: &str) {
    let len = u32::try_from(field.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&field.as_bytes()[..len as usize]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_layout() {
        let b = RecordBinding {
            table: "users",
            id: "42",
            tenant: Some("acme"),
            schema_version: 7,
        };
        let mut want = b"mbr-seal-binding/1".to_vec();
        want.extend_from_slice(&[0, 0, 0, 5]);
        want.extend_from_slice(b"users");
        want.extend_from_slice(&[0, 0, 0, 2]);
        want.extend_from_slice(b"42");
        want.push(1);
        want.extend_from_slice(&[0, 0, 0, 4]);
        want.extend_from_slice(b"acme");
        want.extend_from_slice(&[0, 0, 0, 7]);
        assert_eq!(b.canonical(), want);
    }

    #[test]
    fn tenant_none_differs_from_empty() {
        let none = RecordBinding {
            table: "t",
            id: "i",
            tenant: None,
            schema_version: 0,
        };
        let empty = RecordBinding {
            tenant: Some(""),
            ..none
        };
        assert_ne!(none.canonical(), empty.canonical());
        assert_eq!(none.canonical().len() + 4, empty.canonical().len());
    }

    #[test]
    fn fields_cannot_shift_into_each_other() {
        let a = RecordBinding {
            table: "ab",
            id: "c",
            tenant: None,
            schema_version: 0,
        };
        let b = RecordBinding {
            table: "a",
            id: "bc",
            ..a
        };
        assert_ne!(a.canonical(), b.canonical());
    }
}
