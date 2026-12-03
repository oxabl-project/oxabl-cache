CREATE TABLE webhooks (
    webhook_id      BYTEA PRIMARY KEY,
    tenant_id       BYTEA NOT NULL,
    cache_id        BYTEA NOT NULL,
    url             TEXT NOT NULL,
    secret          TEXT NOT NULL,
    events          TEXT NOT NULL,
    created_by      BYTEA NOT NULL,
    created_at      BIGINT NOT NULL,
    last_attempt_at BIGINT,
    last_status     TEXT,
    failures        BIGINT NOT NULL DEFAULT 0,
    failing_since   BIGINT,
    retry_at        BIGINT,
    disabled_at     BIGINT
);
CREATE INDEX webhooks_cache ON webhooks (cache_id, created_at);
CREATE INDEX webhooks_tenant ON webhooks (tenant_id);

ALTER TABLE event_outbox ADD COLUMN webhook_id BYTEA;
DROP INDEX event_outbox_due;
CREATE INDEX event_outbox_due ON event_outbox (next_attempt_at, created_at)
    WHERE delivered_at IS NULL AND webhook_id IS NULL;
CREATE INDEX event_outbox_webhook_due ON event_outbox (next_attempt_at, webhook_id, created_at)
    WHERE delivered_at IS NULL AND webhook_id IS NOT NULL;
CREATE INDEX event_outbox_webhook ON event_outbox (webhook_id) WHERE webhook_id IS NOT NULL;
