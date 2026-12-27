use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::models::Point;

/// Кэш результатов геокодера по нормализованному ключу запроса.
pub trait GeoCache: Send + Sync {
    fn get(&self, key: &str) -> Option<Point>;
    fn put(&self, key: &str, point: &Point);
}

/// Простой in-memory кэш (на время жизни процесса).
#[derive(Default)]
pub struct MemoryGeoCache {
    entries: Mutex<HashMap<String, Point>>,
}

impl MemoryGeoCache {
    pub fn new() -> Self {
        Self::default()
    }
}

impl GeoCache for MemoryGeoCache {
    fn get(&self, key: &str) -> Option<Point> {
        let guard = self.entries.lock().ok()?;
        guard.get(key).cloned()
    }

    fn put(&self, key: &str, point: &Point) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.insert(key.to_string(), point.clone());
        }
    }
}

/// SQLite-кэш координат (таблица `geocode_cache`, совместимая со старым сервером).
pub struct SqliteGeoCache {
    conn: Mutex<rusqlite::Connection>,
}

impl SqliteGeoCache {
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = rusqlite::Connection::open(path)?;
        let cache = Self {
            conn: Mutex::new(conn),
        };
        cache.ensure_table()?;
        Ok(cache)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = rusqlite::Connection::open_in_memory()?;
        let cache = Self {
            conn: Mutex::new(conn),
        };
        cache.ensure_table()?;
        Ok(cache)
    }

    /// Создаёт таблицу кэша геокодера, если её нет.
    pub fn ensure_table(&self) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "CREATE TABLE IF NOT EXISTS geocode_cache(
                query TEXT PRIMARY KEY,
                lat REAL NOT NULL,
                lon REAL NOT NULL,
                label TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL
            )",
            [],
        )?;
        Ok(())
    }
}

impl GeoCache for SqliteGeoCache {
    fn get(&self, key: &str) -> Option<Point> {
        let conn = self.conn.lock().ok()?;
        let mut stmt = conn
            .prepare("SELECT lat,lon,label FROM geocode_cache WHERE query=?")
            .ok()?;
        let mut rows = stmt.query([key]).ok()?;
        let row = rows.next().ok()??;
        let lat: f64 = row.get(0).ok()?;
        let lon: f64 = row.get(1).ok()?;
        let label: String = row.get(2).ok()?;
        Some(Point {
            lat,
            lon,
            label,
            confident: true,
            ..Point::default()
        })
    }

    fn put(&self, key: &str, point: &Point) {
        let Ok(conn) = self.conn.lock() else {
            return;
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let _ = conn.execute(
            "INSERT INTO geocode_cache(query,lat,lon,label,updated_at) VALUES(?,?,?,?,?)
             ON CONFLICT(query) DO UPDATE SET lat=excluded.lat, lon=excluded.lon, label=excluded.label, updated_at=excluded.updated_at",
            rusqlite::params![key, point.lat, point.lon, point.label, now],
        );
    }
}
