-- Which antenna the operator said was in use, when, and how strongly others
-- received the operator meanwhile. Contacts never refer to either.
CREATE TABLE antenna_stays (
    from_ms INTEGER PRIMARY KEY NOT NULL,
    to_ms INTEGER NOT NULL CHECK(to_ms >= from_ms),
    antenna TEXT NOT NULL CHECK(antenna <> '')
);
CREATE TABLE signals (
    callsign TEXT NOT NULL,
    reporter TEXT NOT NULL,
    band TEXT NOT NULL,
    mode TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    db INTEGER NOT NULL,
    antenna TEXT NOT NULL,
    PRIMARY KEY (callsign, reporter, band, mode, at_ms)
) WITHOUT ROWID;
CREATE INDEX signals_by_time ON signals(at_ms);
