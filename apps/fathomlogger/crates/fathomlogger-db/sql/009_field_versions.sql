-- Every state of a contact shared through an activation. A version never
-- changes: its ID is a hash of the contact, the versions it replaced and
-- whether it is a deletion, so equal IDs mean equal history. Rows are only
-- added, and exchanging them is a set union.
CREATE TABLE field_versions (
    id BLOB PRIMARY KEY NOT NULL CHECK(length(id) = 32),
    event_id BLOB NOT NULL REFERENCES activation_contacts(event_id),
    parents BLOB NOT NULL CHECK(length(parents) % 32 = 0),
    deleted INTEGER NOT NULL CHECK(deleted IN (0, 1)),
    qso_json TEXT NOT NULL
);
CREATE INDEX field_versions_by_event ON field_versions(event_id);

-- The version this log shows for the contact.
CREATE TABLE field_heads (
    event_id BLOB PRIMARY KEY NOT NULL REFERENCES activation_contacts(event_id),
    version BLOB NOT NULL REFERENCES field_versions(id)
);
