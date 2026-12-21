//! The trigger that wakes listeners when rows are inserted.

use sqlx::PgPool;

use crate::error::{Error, Result, channel, qualified};

/// The longest channel name: the trigger function is `mbr_feed_notify_<channel>`, and Postgres
/// names are at most 63 bytes.
pub const MAX_TRIGGER_CHANNEL: usize = 47;

/// SQL that installs a statement-level `AFTER INSERT` trigger that notifies `channel`.
///
/// One insert statement sends one notification, however many rows
/// it adds; the payload is empty because a notification only wakes. Put it in a migration.
///
/// # Errors
/// [`Error::Identifier`] when `table` or `channel` is not a plain identifier (`channel` at most
/// [`MAX_TRIGGER_CHANNEL`] bytes).
pub fn notify_trigger_sql(table: &str, channel_name: &str) -> Result<String> {
    let table_sql = qualified(table)?;
    let channel_name = channel(channel_name, MAX_TRIGGER_CHANNEL)?;
    let function = match table.split_once('.') {
        Some((schema, _)) => format!("\"{schema}\".\"mbr_feed_notify_{channel_name}\""),
        None => format!("\"mbr_feed_notify_{channel_name}\""),
    };
    Ok(format!(
        "CREATE OR REPLACE FUNCTION {function}() RETURNS trigger LANGUAGE plpgsql AS $mbr_feed$\n\
         BEGIN\n    PERFORM pg_notify('{channel_name}', '');\n    RETURN NULL;\nEND\n$mbr_feed$;\n\
         DROP TRIGGER IF EXISTS \"mbr_feed_notify\" ON {table_sql};\n\
         CREATE TRIGGER \"mbr_feed_notify\" AFTER INSERT ON {table_sql}\n    \
         FOR EACH STATEMENT EXECUTE FUNCTION {function}();\n"
    ))
}

/// Run [`notify_trigger_sql`] now, for tests and quick starts (production puts the SQL in a
/// migration).
///
/// # Errors
/// [`Error::Identifier`] as for [`notify_trigger_sql`], or [`Error::Query`].
pub async fn install_notify_trigger(pool: &PgPool, table: &str, channel_name: &str) -> Result<()> {
    let sql = notify_trigger_sql(table, channel_name)?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await
        .map_err(Error::Query)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trigger_is_statement_level_with_an_empty_payload() {
        let sql = notify_trigger_sql("app.world_events", "world_events").unwrap();
        assert!(sql.contains("ON \"app\".\"world_events\""), "{sql}");
        assert!(sql.contains("FOR EACH STATEMENT"), "{sql}");
        assert!(sql.contains("pg_notify('world_events', '')"), "{sql}");
        assert!(
            sql.contains("\"app\".\"mbr_feed_notify_world_events\"()"),
            "{sql}"
        );
    }

    #[test]
    fn bad_names_are_refused() {
        assert!(notify_trigger_sql("t'; --", "c").is_err());
        assert!(notify_trigger_sql("t", "c'); --").is_err());
        assert!(notify_trigger_sql("t", &"c".repeat(48)).is_err());
    }
}
