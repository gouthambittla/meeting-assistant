CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE meetings (
    id          TEXT PRIMARY KEY,
    source      TEXT NOT NULL,
    json        TEXT NOT NULL,
    start_utc   TEXT NOT NULL,
    end_utc     TEXT NOT NULL,
    reminded_at TEXT,
    fetched_at  TEXT NOT NULL
);

CREATE INDEX idx_meetings_start_utc ON meetings (start_utc);
