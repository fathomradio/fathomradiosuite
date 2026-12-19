-- Where a contact from another app, or a saved draft, came from. One contact
-- per key, so a replayed or relayed event leaves one record.
CREATE TABLE qso_sources (
    source_key TEXT PRIMARY KEY NOT NULL CHECK(length(source_key) BETWEEN 1 AND 512),
    qso_id INTEGER NOT NULL REFERENCES qsos(id)
);
CREATE INDEX qso_sources_by_qso ON qso_sources(qso_id);
