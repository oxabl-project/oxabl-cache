CREATE TABLE event_outbox (
    event_id        BLOB PRIMARY KEY,
    kind            TEXT NOT NULL,
    tenant_id       BLOB NOT NULL,
    data            TEXT NOT NULL,
    dedup_key       TEXT NOT NULL UNIQUE,
    created_at      INTEGER NOT NULL,
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    delivered_at    INTEGER
);
CREATE INDEX event_outbox_due ON event_outbox (next_attempt_at, created_at)
    WHERE delivered_at IS NULL;
CREATE INDEX event_outbox_delivered ON event_outbox (delivered_at)
    WHERE delivered_at IS NOT NULL;
CREATE INDEX event_outbox_tenant ON event_outbox (tenant_id);

CREATE TABLE event_marks (
    subject   TEXT PRIMARY KEY,
    tenant_id BLOB NOT NULL,
    level     INTEGER NOT NULL,
    until     INTEGER NOT NULL
);
CREATE INDEX event_marks_tenant ON event_marks (tenant_id);
CREATE INDEX event_marks_until ON event_marks (until);

CREATE INDEX tokens_expiry ON tokens (expires_at) WHERE revoked_at IS NULL;
