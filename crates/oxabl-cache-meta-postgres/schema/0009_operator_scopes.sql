ALTER TABLE tenants ADD COLUMN suspended_at BIGINT;
UPDATE tenants SET suspended_at = EXTRACT(EPOCH FROM now())::bigint WHERE status = 1;

ALTER TABLE operator_tokens ADD COLUMN scopes BIGINT CHECK (scopes IS NULL OR scopes > 0);

ALTER TABLE consumed_id_tokens ADD COLUMN tenant_id BYTEA;
