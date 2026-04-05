PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS users (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT    UNIQUE NOT NULL,
    pw_hash  TEXT    NOT NULL,
    is_admin INTEGER NOT NULL DEFAULT 0,
    created  TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS api_keys (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key_hash   TEXT    NOT NULL,
    key_prefix TEXT    NOT NULL,
    name       TEXT    NOT NULL,
    created    TEXT    NOT NULL DEFAULT (datetime('now')),
    last_used  TEXT
);

CREATE TABLE IF NOT EXISTS devices (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    device_key TEXT    UNIQUE NOT NULL,
    usb_serial TEXT,
    name       TEXT,
    created    TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS device_tags (
    device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    key       TEXT    NOT NULL,
    value     TEXT    NOT NULL,
    PRIMARY KEY (device_id, key)
);
