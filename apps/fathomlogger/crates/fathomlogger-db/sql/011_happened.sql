-- What other apps say has happened, such as a file that arrived. Kept only
-- when the operator asks, like heard stations, and with the same columns to
-- search by. It never refers to a contact.
CREATE TABLE happened (
    id INTEGER PRIMARY KEY NOT NULL,
    event_id TEXT NOT NULL,
    reporter TEXT NOT NULL,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    callsign TEXT NOT NULL,
    freq_hz INTEGER,
    band TEXT,
    mode TEXT,
    comment TEXT NOT NULL,
    first_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL CHECK(last_ms >= first_ms),
    UNIQUE (reporter, event_id)
);
CREATE INDEX happened_by_time ON happened(last_ms);
