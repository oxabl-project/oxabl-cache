CREATE TABLE sign_in_clients (
    tenant_id     BLOB NOT NULL REFERENCES tenants (tenant_id),
    flow          TEXT NOT NULL CHECK (flow IN ('device', 'loopback')),
    client_id     TEXT NOT NULL,
    client_secret TEXT,
    state         TEXT NOT NULL CHECK (state IN ('active', 'pending', 'held')),
    subject       TEXT,
    pending_until INTEGER,
    set_at        INTEGER NOT NULL,
    PRIMARY KEY (tenant_id, flow)
);
