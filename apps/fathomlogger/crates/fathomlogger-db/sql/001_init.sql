CREATE TABLE station_profiles (
    id INTEGER PRIMARY KEY,
    callsign TEXT NOT NULL,
    operator TEXT,
    grid TEXT,
    dxcc INTEGER,
    power_w REAL,
    antenna TEXT,
    rig TEXT,
    my_sig TEXT,
    my_sig_info TEXT,
    is_default INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE qsos (
    id INTEGER PRIMARY KEY,
    callsign TEXT NOT NULL,
    station_callsign TEXT,
    operator TEXT,
    qso_date TEXT NOT NULL,
    time_on TEXT NOT NULL,
    time_off TEXT,
    band TEXT,
    mode TEXT,
    submode TEXT,
    freq_hz INTEGER,
    rst_sent TEXT,
    rst_rcvd TEXT,
    grid TEXT,
    dxcc INTEGER,
    state TEXT,
    cqz INTEGER,
    ituz INTEGER,
    iota TEXT,
    sig TEXT,
    sig_info TEXT,
    my_sig TEXT,
    my_sig_info TEXT,
    comment TEXT,
    name TEXT,
    contest_id TEXT,
    stx TEXT,
    srx TEXT,
    tx_pwr TEXT,
    station_profile_id INTEGER REFERENCES station_profiles(id),
    adif_json TEXT NOT NULL,
    inserted_at TEXT NOT NULL
);

CREATE INDEX qsos_call ON qsos(callsign);
CREATE INDEX qsos_date ON qsos(qso_date, time_on);

CREATE VIRTUAL TABLE qsos_fts USING fts5(
    callsign,
    comment,
    sig_info,
    my_sig_info,
    grid,
    content='qsos',
    content_rowid='id',
    tokenize = 'unicode61 tokenchars ''-/'' remove_diacritics 2'
);

CREATE TRIGGER qsos_ai AFTER INSERT ON qsos BEGIN
    INSERT INTO qsos_fts(rowid, callsign, comment, sig_info, my_sig_info, grid)
    VALUES (
        new.id,
        new.callsign,
        coalesce(new.comment, ''),
        coalesce(new.sig_info, ''),
        coalesce(new.my_sig_info, ''),
        coalesce(new.grid, '')
    );
END;

CREATE TRIGGER qsos_ad AFTER DELETE ON qsos BEGIN
    INSERT INTO qsos_fts(qsos_fts, rowid, callsign, comment, sig_info, my_sig_info, grid)
    VALUES (
        'delete',
        old.id,
        old.callsign,
        coalesce(old.comment, ''),
        coalesce(old.sig_info, ''),
        coalesce(old.my_sig_info, ''),
        coalesce(old.grid, '')
    );
END;

CREATE TRIGGER qsos_au AFTER UPDATE ON qsos BEGIN
    INSERT INTO qsos_fts(qsos_fts, rowid, callsign, comment, sig_info, my_sig_info, grid)
    VALUES (
        'delete',
        old.id,
        old.callsign,
        coalesce(old.comment, ''),
        coalesce(old.sig_info, ''),
        coalesce(old.my_sig_info, ''),
        coalesce(old.grid, '')
    );
    INSERT INTO qsos_fts(rowid, callsign, comment, sig_info, my_sig_info, grid)
    VALUES (
        new.id,
        new.callsign,
        coalesce(new.comment, ''),
        coalesce(new.sig_info, ''),
        coalesce(new.my_sig_info, ''),
        coalesce(new.grid, '')
    );
END;

CREATE TABLE parks (
    reference TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    location TEXT NOT NULL DEFAULT ''
);

CREATE TABLE summits (
    reference TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    region TEXT NOT NULL DEFAULT ''
);

CREATE TABLE sync_jobs (
    id INTEGER PRIMARY KEY,
    target TEXT NOT NULL,
    qso_id INTEGER,
    callsign TEXT,
    state TEXT NOT NULL,
    attempts INTEGER NOT NULL,
    max_attempts INTEGER NOT NULL,
    next_attempt_ms INTEGER NOT NULL,
    started_at_ms INTEGER,
    last_error TEXT,
    payload TEXT NOT NULL,
    conflict_json TEXT
);
