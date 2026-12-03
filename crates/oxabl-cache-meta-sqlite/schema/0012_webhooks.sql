CREATE TABLE webhooks (
    webhook_id      BLOB PRIMARY KEY,
    tenant_id       BLOB NOT NULL,
    cache_id        BLOB NOT NULL,
    url             TEXT NOT NULL,
    secret          TEXT NOT NULL,
    events          TEXT NOT NULL,
    created_by      BLOB NOT NULL,
    created_at      INTEGER NOT NULL,
    last_attempt_at INTEGER,
    last_status     TEXT,
    failures        INTEGER NOT NULL DEFAULT 0,
    failing_since   INTEGER,
    retry_at        INTEGER,
    disabled_at     INTEGER
);
CREATE INDEX webhooks_cache ON webhooks (cache_id, created_at);
CREATE INDEX webhooks_tenant ON webhooks (tenant_id);

ALTER TABLE event_outbox ADD COLUMN webhook_id BLOB;
DROP INDEX event_outbox_due;
CREATE INDEX event_outbox_due ON event_outbox (next_attempt_at, created_at)
    WHERE delivered_at IS NULL AND webhook_id IS NULL;
CREATE INDEX event_outbox_webhook_due ON event_outbox (next_attempt_at, webhook_id, created_at)
    WHERE delivered_at IS NULL AND webhook_id IS NOT NULL;
CREATE INDEX event_outbox_webhook ON event_outbox (webhook_id) WHERE webhook_id IS NOT NULL;
