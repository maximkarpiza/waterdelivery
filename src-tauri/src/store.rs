use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::time::Duration;

pub const SCHEMA: &str = r#"
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS outbox(id INTEGER PRIMARY KEY AUTOINCREMENT, entity TEXT NOT NULL, data TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS outbox_ops(local_id INTEGER PRIMARY KEY AUTOINCREMENT, op_id TEXT NOT NULL UNIQUE, entity TEXT NOT NULL, entity_id TEXT NOT NULL DEFAULT '', data TEXT NOT NULL, hlc INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS local_audit(id INTEGER PRIMARY KEY AUTOINCREMENT, seq INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL DEFAULT 0, user_id TEXT NOT NULL DEFAULT '', user_name TEXT NOT NULL DEFAULT '', entity TEXT NOT NULL DEFAULT '', entity_id TEXT NOT NULL DEFAULT '', action TEXT NOT NULL DEFAULT '', details TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS auto_call_done(call_id INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS call_drafts(id TEXT PRIMARY KEY, call_id INTEGER NOT NULL DEFAULT 0, phone TEXT NOT NULL DEFAULT '', day TEXT NOT NULL DEFAULT '', data TEXT NOT NULL, created_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0, edited INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX IF NOT EXISTS idx_call_drafts_call ON call_drafts(phone, day) WHERE call_id > 0;
CREATE TABLE IF NOT EXISTS geocode_cache(query TEXT PRIMARY KEY, lat REAL NOT NULL, lon REAL NOT NULL, label TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS synced_calls(id TEXT PRIMARY KEY, db_synced_at INTEGER NOT NULL DEFAULT 0, history_synced_at INTEGER NOT NULL DEFAULT 0, name TEXT NOT NULL DEFAULT '', db_sig TEXT NOT NULL DEFAULT '', hist_sig TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS calls_cache(id TEXT PRIMARY KEY, user_id TEXT NOT NULL DEFAULT '', user_name TEXT NOT NULL DEFAULT '', phone TEXT NOT NULL DEFAULT '', contact_name TEXT NOT NULL DEFAULT '', call_type TEXT NOT NULL DEFAULT '', incoming_at INTEGER NOT NULL DEFAULT 0, duration_sec INTEGER NOT NULL DEFAULT 0, processed INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0, deleted INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS outbox_ops_created_idx ON outbox_ops(local_id);
"#;

pub fn open(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    let _ = conn.busy_timeout(Duration::from_secs(5));
    Ok(conn)
}

pub fn init_db(path: &Path) -> Result<(), String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    let _ = conn.busy_timeout(Duration::from_secs(5));
    conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    // Миграции старых локальных баз (Wails/прошлые версии)
    let _ = conn.execute(
        "ALTER TABLE synced_calls ADD COLUMN name TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE synced_calls ADD COLUMN db_sig TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE synced_calls ADD COLUMN hist_sig TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE call_drafts ADD COLUMN edited INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE calls_cache ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0",
        [],
    );
    Ok(())
}

pub fn kv_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM kv WHERE key = ?1", params![key], |r| {
        r.get(0)
    })
    .optional()
    .ok()
    .flatten()
}

pub fn kv_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn kv_get_str(path: &Path, key: &str) -> Option<String> {
    let conn = open(path).ok()?;
    kv_get(&conn, key)
}

pub fn kv_set_str(path: &Path, key: &str, value: &str) -> Result<(), String> {
    let conn = open(path)?;
    kv_set(&conn, key, value)
}

pub fn kv_int(path: &Path, key: &str) -> i64 {
    kv_get_str(path, key)
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

pub fn kv_set_int(path: &Path, key: &str, value: i64) {
    let _ = kv_set_str(path, key, &value.to_string());
}

pub fn kv_delete(path: &Path, keys: &[&str]) {
    if let Ok(conn) = open(path) {
        for key in keys {
            let _ = conn.execute("DELETE FROM kv WHERE key = ?1", params![key]);
        }
    }
}

pub fn exec(path: &Path, sql: &str) {
    if let Ok(conn) = open(path) {
        let _ = conn.execute_batch(sql);
    }
}
