-- Who sat at this computer, when. A new shift ends the one before it, so at
-- most one is open. Contacts keep their own copy of what matters to them.
CREATE TABLE shifts (
    id INTEGER PRIMARY KEY NOT NULL,
    station_callsign TEXT NOT NULL,
    operator TEXT,
    helper TEXT,
    position TEXT,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER CHECK(end_ms IS NULL OR end_ms >= start_ms)
);
CREATE UNIQUE INDEX shifts_open ON shifts((end_ms IS NULL)) WHERE end_ms IS NULL;
CREATE INDEX shifts_by_time ON shifts(start_ms);
