-- Stations other receivers reported, kept only when the operator asks. A row
-- is one stay on one frequency, however often it was reported. This is
-- evidence of reception. It never refers to a contact, so deleting it leaves
-- the log alone.
CREATE TABLE heard (
    id INTEGER PRIMARY KEY NOT NULL,
    source TEXT NOT NULL,
    reporter TEXT NOT NULL,
    callsign TEXT NOT NULL,
    freq_hz INTEGER NOT NULL,
    band TEXT,
    mode TEXT,
    comment TEXT NOT NULL,
    first_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL CHECK(last_ms >= first_ms)
);
CREATE INDEX heard_by_call ON heard(callsign, last_ms);
CREATE INDEX heard_by_time ON heard(last_ms);
