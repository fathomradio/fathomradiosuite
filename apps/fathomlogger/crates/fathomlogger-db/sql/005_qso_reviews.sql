-- A contact offered again under a stored source key with different content.
-- The stored contact is kept; the offered one waits here until the operator
-- reviews it. The same offer is held once.
CREATE TABLE qso_reviews (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_key TEXT NOT NULL REFERENCES qso_sources(source_key),
    qso_id INTEGER NOT NULL REFERENCES qsos(id),
    offered_json TEXT NOT NULL,
    UNIQUE(source_key, offered_json)
);
