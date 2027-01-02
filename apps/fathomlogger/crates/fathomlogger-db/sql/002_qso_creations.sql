-- Local creation journal. No destination or upload permission is implied.
CREATE TABLE qso_creations (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id BLOB NOT NULL UNIQUE CHECK(length(event_id) = 16),
    qso_id INTEGER NOT NULL UNIQUE REFERENCES qsos(id),
    revision INTEGER NOT NULL DEFAULT 1 CHECK(revision > 0)
);

-- Existing rows get identities once, inside the migration transaction.
INSERT INTO qso_creations(event_id, qso_id)
SELECT randomblob(16), id FROM qsos ORDER BY id;

CREATE TRIGGER journal_qso_creation AFTER INSERT ON qsos BEGIN
    INSERT INTO qso_creations(event_id, qso_id) VALUES(randomblob(16), new.id);
END;
