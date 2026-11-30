CREATE TABLE access_policies (
    tenant_id  BYTEA NOT NULL,
    name       TEXT NOT NULL,
    issuer     TEXT NOT NULL,
    claim      TEXT NOT NULL,
    value_hash BYTEA NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (tenant_id, name),
    FOREIGN KEY (tenant_id, issuer) REFERENCES oidc_issuers (tenant_id, issuer)
);
CREATE INDEX access_policies_issuer ON access_policies (tenant_id, issuer);

CREATE TABLE access_policy_grants (
    tenant_id BYTEA NOT NULL,
    name      TEXT NOT NULL,
    cache_id  BYTEA NOT NULL,
    scopes    BIGINT NOT NULL CHECK (scopes > 0),
    PRIMARY KEY (tenant_id, name, cache_id),
    FOREIGN KEY (tenant_id, name) REFERENCES access_policies (tenant_id, name)
);
CREATE INDEX access_policy_grants_cache ON access_policy_grants (cache_id);

CREATE TABLE tenant_sign_in (
    tenant_id BYTEA PRIMARY KEY REFERENCES tenants (tenant_id),
    issuer    TEXT NOT NULL,
    FOREIGN KEY (tenant_id, issuer) REFERENCES oidc_issuers (tenant_id, issuer)
);

CREATE TABLE join_requests (
    request_id   BYTEA PRIMARY KEY,
    tenant_id    BYTEA NOT NULL REFERENCES tenants (tenant_id),
    cache_id     BYTEA NOT NULL,
    principal_id BYTEA NOT NULL,
    label        TEXT NOT NULL,
    descriptor   TEXT NOT NULL,
    id_token     TEXT NOT NULL,
    created_at   BIGINT NOT NULL,
    state        BIGINT NOT NULL CHECK (state IN (0, 1, 2)),
    decided_at   BIGINT
);
CREATE INDEX join_requests_cache ON join_requests (cache_id, state, created_at);

CREATE TABLE owner_vaults (
    cache_id     BYTEA NOT NULL,
    principal_id BYTEA NOT NULL,
    tenant_id    BYTEA NOT NULL REFERENCES tenants (tenant_id),
    blob         BYTEA NOT NULL,
    version      BIGINT NOT NULL CHECK (version >= 1),
    updated_at   BIGINT NOT NULL,
    PRIMARY KEY (cache_id, principal_id)
);
