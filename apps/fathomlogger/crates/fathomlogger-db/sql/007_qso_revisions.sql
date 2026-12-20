-- A deleted contact stays in the file, hidden, so it can be restored with its
-- original ID and its creation and source keys stay known. A replay of the same
-- contact then finds it instead of storing it again.
ALTER TABLE qsos ADD COLUMN deleted_at_ms INTEGER;

-- Every edit, deletion and restore: the contact before, and after unless it
-- was deleted. The contact's current revision is in qso_creations.
CREATE TABLE qso_revisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    qso_id INTEGER NOT NULL REFERENCES qsos(id),
    revision INTEGER NOT NULL CHECK(revision > 1),
    kind TEXT NOT NULL CHECK(kind IN ('edit', 'delete', 'restore')),
    at_ms INTEGER NOT NULL,
    before_json TEXT NOT NULL,
    after_json TEXT,
    UNIQUE(qso_id, revision)
);
