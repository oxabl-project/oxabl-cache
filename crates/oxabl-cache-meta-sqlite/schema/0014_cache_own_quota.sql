-- A cache's hard limit is the smaller of its own hard quota and its tenant's; a cache without
-- an own quota follows its tenant's. A cache of a tenant with a hard quota follows it when its
-- stored quota is the shipped [defaults] hard_quota (20 GiB) or at least the tenant's current
-- quota: such a stored quota is never in force over the tenant's, and both are what a cache
-- created without hard_bytes received. Every other stored quota, and every quota of a cache
-- whose tenant has none, stays the cache's own.
ALTER TABLE caches ADD COLUMN own_hard_bytes INTEGER
    CHECK (own_hard_bytes IS NULL OR own_hard_bytes >= 0);

UPDATE caches SET own_hard_bytes = hard_bytes
WHERE NOT EXISTS (
    SELECT 1 FROM tenants
    WHERE tenants.tenant_id = caches.tenant_id
      AND tenants.hard_bytes IS NOT NULL
      AND (caches.hard_bytes = 21474836480 OR caches.hard_bytes >= tenants.hard_bytes)
);

-- caches.hard_bytes stays for the previous release's nodes during a rolling upgrade: the
-- server keeps writing the limit in force at write time into it. Migration 15 drops it.
