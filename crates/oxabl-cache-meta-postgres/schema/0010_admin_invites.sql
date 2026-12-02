ALTER TABLE oidc_issuers ADD COLUMN required_claim TEXT;
ALTER TABLE oidc_issuers ADD COLUMN required_value_hash BYTEA;
ALTER TABLE oidc_issuers ADD CONSTRAINT oidc_issuers_required_claim
    CHECK ((required_claim IS NULL) = (required_value_hash IS NULL));

CREATE TABLE admin_invites (
    invite_id   BYTEA PRIMARY KEY,
    tenant_id   BYTEA NOT NULL REFERENCES tenants (tenant_id),
    secret_hash BYTEA NOT NULL,
    created_by  BYTEA NOT NULL,
    created_at  BIGINT NOT NULL,
    expires_at  BIGINT NOT NULL
);
CREATE INDEX admin_invites_tenant ON admin_invites (tenant_id, expires_at);
