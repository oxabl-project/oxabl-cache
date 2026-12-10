-- A cache without a hard quota of its own follows its tenant's. A cache keeps its stored
-- quota as its own unless it is the shipped [defaults] hard_quota (20 GiB) or at least its
-- tenant's current hard quota: both are what a cache created without hard_bytes received.
ALTER TABLE caches ADD COLUMN own_hard_bytes INTEGER
    CHECK (own_hard_bytes IS NULL OR own_hard_bytes >= 0);

UPDATE caches SET own_hard_bytes = hard_bytes
WHERE hard_bytes <> 21474836480
  AND NOT EXISTS (
      SELECT 1 FROM tenants
      WHERE tenants.tenant_id = caches.tenant_id
        AND tenants.hard_bytes IS NOT NULL
        AND caches.hard_bytes >= tenants.hard_bytes
  );

ALTER TABLE caches DROP COLUMN hard_bytes;
