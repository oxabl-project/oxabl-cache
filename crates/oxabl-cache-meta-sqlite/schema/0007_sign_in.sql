CREATE TABLE access_policies (
    tenant_id  BLOB NOT NULL,
    name       TEXT NOT NULL,
    issuer     TEXT NOT NULL,
    claim      TEXT NOT NULL,
    value_hash BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (tenant_id, name),
    FOREIGN KEY (tenant_id, issuer) REFERENCES oidc_issuers (tenant_id, issuer)
);
CREATE INDEX access_policies_issuer ON access_policies (tenant_id, issuer);

CREATE TABLE access_policy_grants (
    tenant_id BLOB NOT NULL,
    name      TEXT NOT NULL,
    cache_id  BLOB NOT NULL,
    scopes    INTEGER NOT NULL CHECK (scopes > 0),
    PRIMARY KEY (tenant_id, name, cache_id),
    FOREIGN KEY (tenant_id, name) REFERENCES access_policies (tenant_id, name)
);
CREATE INDEX access_policy_grants_cache ON access_policy_grants (cache_id);

CREATE TABLE tenant_sign_in (
    tenant_id BLOB PRIMARY KEY REFERENCES tenants (tenant_id),
    issuer    TEXT NOT NULL,
    FOREIGN KEY (tenant_id, issuer) REFERENCES oidc_issuers (tenant_id, issuer)
);

CREATE TABLE join_requests (
    request_id   BLOB PRIMARY KEY,
    tenant_id    BLOB NOT NULL REFERENCES tenants (tenant_id),
    cache_id     BLOB NOT NULL,
    principal_id BLOB NOT NULL,
    label        TEXT NOT NULL,
    descriptor   TEXT NOT NULL,
    id_token     TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    state        INTEGER NOT NULL CHECK (state IN (0, 1, 2)),
    decided_at   INTEGER
);
CREATE INDEX join_requests_cache ON join_requests (cache_id, state, created_at);

CREATE TABLE owner_vaults (
    cache_id     BLOB NOT NULL,
    principal_id BLOB NOT NULL,
    tenant_id    BLOB NOT NULL REFERENCES tenants (tenant_id),
    blob         BLOB NOT NULL,
    version      INTEGER NOT NULL CHECK (version >= 1),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (cache_id, principal_id)
);
