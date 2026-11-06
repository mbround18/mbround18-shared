//! Keyset paging over any `SELECT`.
//!
//! The caller's SQL becomes a subquery, the decoded cursor becomes a row-value predicate and `LIMIT limit + 1` tells [`Page::from_rows`] whether a next
//! page exists. Works on Postgres and SQLite.

use sqlx::database::Database;
use sqlx::encode::Encode;
use sqlx::query_builder::QueryBuilder;
use sqlx::{Executor, FromRow, IntoArguments, Type};
use tracing::{Instrument as _, info_span};

use crate::{Cursor, Keyset, Limit, Page, Result, ResultExt as _, StoreError};

/// A keyset whose components bind as SQL parameters, in `ORDER BY` column order.
///
/// Implemented for tuples of up to four bindable values; `#[derive(Serialize,
/// Deserialize)]` structs implement [`Keyset`] but need a tuple to bind.
pub trait BindKeyset<DB: Database>: Keyset {
    /// Number of components (must equal the number of order columns).
    const ARITY: usize;
    /// Push each component with `push_bind`, in order.
    fn push_binds(self, qb: &mut QueryBuilder<DB>);
}

macro_rules! bind_tuple {
    ($n:literal; $($t:ident . $i:tt),+) => {
        impl<DB: Database, $($t),+> BindKeyset<DB> for ($($t,)+)
        where
            $($t: Keyset + for<'q> Encode<'q, DB> + Type<DB>,)+
        {
            const ARITY: usize = $n;
            fn push_binds(self, qb: &mut QueryBuilder<DB>) {
                let mut sep = qb.separated(", ");
                $(sep.push_bind(self.$i);)+
            }
        }
    };
}
bind_tuple!(1; A.0);
bind_tuple!(2; A.0, B.1);
bind_tuple!(3; A.0, B.1, C.2);
bind_tuple!(4; A.0, B.1, C.2, D.3);

/// Column names allowed in `ORDER BY`: `[a-z_][a-z0-9_]*` with an optional single `table.`
/// qualifier. Anything else is a programming error reported as `StoreError::Config`.
fn valid_column(name: &str) -> bool {
    let mut parts = name.split('.');
    let ok = |p: &str| {
        let mut chars = p.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    match (parts.next(), parts.next(), parts.next()) {
        (Some(a), None, _) => ok(a),
        (Some(a), Some(b), None) => ok(a) && ok(b),
        _ => false,
    }
}

/// Fetch one page of `base_sql` ordered ascending by `order` (the keyset columns, as they are
/// named in the result set).
///
/// The query becomes `SELECT * FROM (<base_sql>) AS page [WHERE (order...) > (cursor...)]
/// ORDER BY order... LIMIT limit + 1`; `base_sql` must therefore not end in `ORDER BY` or
/// `LIMIT`. `keyset_of` extracts the keyset of a row for the `next_cursor`.
///
/// # Errors
/// `StoreError::InvalidCursor` before any query when `cursor` does not decode as `K`;
/// `StoreError::Config` when `order` is empty, holds an invalid column name or its length
/// differs from `K::ARITY`; otherwise classified database errors.
pub async fn fetch_page<'e, DB, E, T, K>(
    exec: E,
    base_sql: &str,
    order: &[&str],
    cursor: Option<&Cursor>,
    limit: Limit,
    keyset_of: impl Fn(&T) -> K,
) -> Result<Page<T>>
where
    DB: Database,
    <DB as Database>::Arguments: IntoArguments<DB> + Default,
    E: Executor<'e, Database = DB>,
    T: for<'r> FromRow<'r, DB::Row> + Send + Unpin,
    K: BindKeyset<DB>,
    i64: for<'q> Encode<'q, DB> + Type<DB>,
{
    if order.is_empty() || order.len() != K::ARITY {
        return Err(StoreError::Config(
            "paging: order columns must match the keyset arity".into(),
        ));
    }
    if let Some(bad) = order.iter().find(|c| !valid_column(c)) {
        return Err(StoreError::Config(format!(
            "paging: invalid order column {bad:?}"
        )));
    }
    let after = cursor.map(Cursor::decode::<K>).transpose()?;

    let span = info_span!("db.page", db.system = DB::NAME, db.operation = "SELECT");
    async {
        let mut qb: QueryBuilder<DB> = QueryBuilder::new("SELECT * FROM (");
        qb.push(base_sql).push(") AS page");
        if let Some(keyset) = after {
            qb.push(" WHERE (");
            qb.push(order.join(", "));
            qb.push(") > (");
            keyset.push_binds(&mut qb);
            qb.push(")");
        }
        qb.push(" ORDER BY ").push(order.join(", "));
        qb.push(" LIMIT ").push_bind(i64::from(limit.fetch_count()));
        let rows: Vec<T> = qb.build_query_as::<T>().fetch_all(exec).await.classify()?;
        Ok(Page::from_rows(rows, limit, keyset_of))
    }
    .instrument(span)
    .await
}

#[cfg(test)]
mod tests {
    use super::valid_column;

    #[test]
    fn column_validation() {
        for ok in ["id", "created_at", "t.id", "_x1"] {
            assert!(valid_column(ok), "{ok}");
        }
        for bad in ["", "Id", "1a", "a.b.c", "a;", "a b", "a.", ".a", "a-b"] {
            assert!(!valid_column(bad), "{bad}");
        }
    }
}
