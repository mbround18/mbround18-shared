-- roanoke: first migration. Migrations run at startup, in file-name order.
CREATE TABLE IF NOT EXISTS greetings (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
