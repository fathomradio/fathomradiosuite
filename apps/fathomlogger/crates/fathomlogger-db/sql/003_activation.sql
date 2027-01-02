-- Explicit association only. Personal contacts stay outside field snapshots.
CREATE TABLE activation_contacts (
    event_id BLOB PRIMARY KEY NOT NULL REFERENCES qso_creations(event_id),
    activation BLOB NOT NULL CHECK(length(activation) = 32)
);
CREATE INDEX activation_by_key ON activation_contacts(activation, event_id);
