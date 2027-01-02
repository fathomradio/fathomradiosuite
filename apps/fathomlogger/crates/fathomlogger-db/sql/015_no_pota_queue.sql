-- The POTA site was an upload target that only queued contacts and never sent
-- any. It is gone, and so are its switch and its queue. The contacts stay.
DELETE FROM sync_targets WHERE target = 'pota';
DELETE FROM sync_jobs WHERE target = 'pota';
