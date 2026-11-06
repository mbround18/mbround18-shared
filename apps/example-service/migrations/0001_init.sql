-- Reference schema owned by the migration role; the serving role (`DATABASE_APP_ROLE`) gets
-- table privileges through the owner's default privileges.
CREATE TABLE IF NOT EXISTS example_counters (
    name       TEXT PRIMARY KEY,
    value      BIGINT NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
