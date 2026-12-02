ALTER TABLE tenants ADD COLUMN suspended_at INTEGER;
UPDATE tenants SET suspended_at = CAST(strftime('%s', 'now') AS INTEGER) WHERE status = 1;

ALTER TABLE operator_tokens ADD COLUMN scopes INTEGER CHECK (scopes IS NULL OR scopes > 0);

ALTER TABLE consumed_id_tokens ADD COLUMN tenant_id BLOB;
