ALTER TABLE oidc_issuers ADD COLUMN required_claim TEXT;
ALTER TABLE oidc_issuers ADD COLUMN required_value_hash BLOB;

CREATE TABLE admin_invites (
    invite_id   BLOB PRIMARY KEY,
    tenant_id   BLOB NOT NULL REFERENCES tenants (tenant_id),
    secret_hash BLOB NOT NULL,
    created_by  BLOB NOT NULL,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL
);
CREATE INDEX admin_invites_tenant ON admin_invites (tenant_id, expires_at);
