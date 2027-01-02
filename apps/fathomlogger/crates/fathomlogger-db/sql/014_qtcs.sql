-- Series of QTCs, which some contests have beside contacts: reports of earlier
-- contacts, passed on to another station. `reports` has one on each line, such
-- as `1307 DA1AA 431`.
CREATE TABLE qtc_series (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    contest_id TEXT NOT NULL COLLATE NOCASE,
    callsign TEXT NOT NULL CHECK(callsign <> ''),
    sent INTEGER NOT NULL CHECK(sent IN (0, 1)),
    qso_date TEXT NOT NULL,
    time_on TEXT NOT NULL,
    freq_hz INTEGER,
    band TEXT,
    mode TEXT NOT NULL,
    number INTEGER NOT NULL CHECK(number > 0),
    reports TEXT NOT NULL
);
CREATE INDEX qtc_series_by_contest ON qtc_series(contest_id, qso_date, time_on);
