-- Upload targets the operator switched on. A target that is absent is off;
-- every target starts off. Its jobs stay in sync_jobs while it is off.
CREATE TABLE sync_targets (
    target TEXT PRIMARY KEY,
    enabled_at_ms INTEGER NOT NULL
);

CREATE INDEX sync_jobs_by_contact ON sync_jobs (target, qso_id);
