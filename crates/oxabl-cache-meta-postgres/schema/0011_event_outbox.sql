CREATE TABLE event_outbox (
    event_id        BYTEA PRIMARY KEY,
    kind            TEXT NOT NULL,
    tenant_id       BYTEA NOT NULL,
    data            TEXT NOT NULL,
    dedup_key       TEXT NOT NULL UNIQUE,
    created_at      BIGINT NOT NULL,
    attempts        BIGINT NOT NULL DEFAULT 0,
    next_attempt_at BIGINT NOT NULL,
    delivered_at    BIGINT
);
CREATE INDEX event_outbox_due ON event_outbox (next_attempt_at, created_at)
    WHERE delivered_at IS NULL;
CREATE INDEX event_outbox_delivered ON event_outbox (delivered_at)
    WHERE delivered_at IS NOT NULL;
CREATE INDEX event_outbox_tenant ON event_outbox (tenant_id);

CREATE TABLE event_marks (
    subject   TEXT PRIMARY KEY,
    tenant_id BYTEA NOT NULL,
    level     BIGINT NOT NULL,
    until     BIGINT NOT NULL
);
CREATE INDEX event_marks_tenant ON event_marks (tenant_id);
CREATE INDEX event_marks_until ON event_marks (until);

CREATE INDEX tokens_expiry ON tokens (expires_at) WHERE revoked_at IS NULL;
