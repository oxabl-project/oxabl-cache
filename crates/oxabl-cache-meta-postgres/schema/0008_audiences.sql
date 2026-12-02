CREATE TABLE oidc_audiences (
    tenant_id BYTEA NOT NULL,
    issuer    TEXT NOT NULL,
    audience  TEXT NOT NULL,
    PRIMARY KEY (tenant_id, issuer, audience),
    FOREIGN KEY (tenant_id, issuer) REFERENCES oidc_issuers (tenant_id, issuer)
);
CREATE UNIQUE INDEX oidc_audiences_pair ON oidc_audiences (issuer, audience);

CREATE TABLE audience_releases (
    issuer      TEXT NOT NULL,
    audience    TEXT NOT NULL,
    released_by BYTEA,
    released_at BIGINT NOT NULL,
    PRIMARY KEY (issuer, audience)
);
CREATE INDEX audience_releases_time ON audience_releases (released_at);

CREATE TABLE consumed_id_tokens (
    issuer     TEXT NOT NULL,
    token_id   TEXT NOT NULL,
    expires_at BIGINT NOT NULL,
    PRIMARY KEY (issuer, token_id)
);
CREATE INDEX consumed_id_tokens_expiry ON consumed_id_tokens (expires_at);

ALTER TABLE tenant_sign_in ADD COLUMN client_id TEXT;
