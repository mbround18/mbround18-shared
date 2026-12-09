//! Error mapping: `mbr-store-mongo`'s classification onto the auth `StoreError` table.

use mbr_auth_core::StoreError;
use mbr_store_mongo::mongodb;

/// Duplicate keys are `Conflict`; everything else means the store is unavailable.
pub(crate) fn map(e: mbr_store_mongo::StoreError) -> StoreError {
    match e {
        mbr_store_mongo::StoreError::Conflict { .. } => StoreError::Conflict,
        other => StoreError::unavailable(other),
    }
}

/// Classify a driver error, then [`map`] it.
pub(crate) fn db(e: mongodb::error::Error) -> StoreError {
    map(mbr_store_mongo::classify(e))
}

/// A stored value that no longer matches the shape the crate expects.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct Corrupt(pub(crate) String);

pub(crate) fn corrupt(what: impl Into<String>) -> StoreError {
    StoreError::serialization(Corrupt(what.into()))
}

/// Read an integer field written as either `Int32` or `Int64`.
pub(crate) fn int_field(
    doc: &mbr_store_mongo::bson::Document,
    key: &str,
) -> Result<i64, StoreError> {
    match doc.get(key) {
        Some(mbr_store_mongo::bson::Bson::Int64(n)) => Ok(*n),
        Some(mbr_store_mongo::bson::Bson::Int32(n)) => Ok(i64::from(*n)),
        other => Err(corrupt(format!("field {key} is not an integer: {other:?}"))),
    }
}

/// A stored count into the port's unsigned type.
pub(crate) fn count(n: i64) -> Result<u64, StoreError> {
    u64::try_from(n).map_err(|_| corrupt(format!("negative count {n}")))
}

/// Build the `auth.store.<op>` span with the OpenTelemetry database attributes.
macro_rules! op_span {
    ($op:literal) => {
        ::tracing::debug_span!(
            concat!("auth.store.", $op),
            "db.system" = "mongodb",
            "db.operation" = $op
        )
    };
}
pub(crate) use op_span;

#[cfg(test)]
mod tests {
    use mbr_store_mongo::bson::doc;

    use super::*;

    #[test]
    fn conflict_maps_to_conflict() {
        assert!(matches!(
            map(mbr_store_mongo::StoreError::conflict("_id_")),
            StoreError::Conflict
        ));
        assert!(matches!(
            map(mbr_store_mongo::StoreError::Conflict { constraint: None }),
            StoreError::Conflict
        ));
    }

    #[test]
    fn everything_else_is_unavailable() {
        for e in [
            mbr_store_mongo::StoreError::unavailable("down"),
            mbr_store_mongo::StoreError::NotFound,
            mbr_store_mongo::StoreError::Config("bad".into()),
            mbr_store_mongo::StoreError::other(Corrupt("x".into())),
        ] {
            assert!(matches!(map(e), StoreError::Unavailable(_)));
        }
    }

    #[test]
    fn int_field_accepts_both_widths() {
        let d = doc! { "a": 3_i32, "b": 4_i64, "c": "x" };
        assert_eq!(int_field(&d, "a").unwrap(), 3);
        assert_eq!(int_field(&d, "b").unwrap(), 4);
        assert!(matches!(
            int_field(&d, "c"),
            Err(StoreError::Serialization(_))
        ));
        assert!(matches!(
            int_field(&d, "missing"),
            Err(StoreError::Serialization(_))
        ));
        assert!(count(-1).is_err());
        assert_eq!(count(7).unwrap(), 7);
    }
}
