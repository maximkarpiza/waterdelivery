use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};

use super::models::{normalize_key, Point, Synonym};

// geocodeVersion is bumped whenever the geocoding logic changes in a way that
// makes previously cached points wrong. The cache is dropped on mismatch.
const GEOCODE_VERSION: &str = "4";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS synonyms (
	original   TEXT PRIMARY KEY,
	corrected  TEXT NOT NULL,
	updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TABLE IF NOT EXISTS geocache (
	key          TEXT PRIMARY KEY,
	lat          REAL NOT NULL,
	lon          REAL NOT NULL,
	label        TEXT NOT NULL DEFAULT '',
	city         TEXT NOT NULL DEFAULT '',
	country      TEXT NOT NULL DEFAULT '',
	country_code TEXT NOT NULL DEFAULT '',
	confident    INTEGER NOT NULL DEFAULT 0,
	updated_at   TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TABLE IF NOT EXISTS meta (
	key   TEXT PRIMARY KEY,
	value TEXT NOT NULL
);
";

const MIGRATE: [&str; 4] = [
    "ALTER TABLE geocache ADD COLUMN country_code TEXT NOT NULL DEFAULT ''",
    "DELETE FROM geocache WHERE country_code = ''",
    "ALTER TABLE synonyms ADD COLUMN display TEXT NOT NULL DEFAULT ''",
    "ALTER TABLE geocache ADD COLUMN confident INTEGER NOT NULL DEFAULT 0",
];

// Store keeps resolved addresses: user synonyms and the geocoding cache.
pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
        }
        let db = Connection::open(path).map_err(|e| e.to_string())?;
        db.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        let _: String = db
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .unwrap_or_default();
        db.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        for q in MIGRATE {
            if let Err(e) = db.execute_batch(q) {
                if !e.to_string().contains("duplicate column") {
                    return Err(e.to_string());
                }
            }
        }
        let mut s = Store { db };
        s.refresh_cache()?;
        Ok(s)
    }

    // refreshCache drops geocoding results produced by an older geocoder version.
    fn refresh_cache(&mut self) -> Result<(), String> {
        let v: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM meta WHERE key = 'geocode_version'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if v.as_deref() == Some(GEOCODE_VERSION) {
            return Ok(());
        }
        self.db
            .execute("DELETE FROM geocache", [])
            .map_err(|e| e.to_string())?;
        self.db
            .execute(
                "INSERT INTO meta (key, value) VALUES ('geocode_version', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![GEOCODE_VERSION],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // Synonym returns the user's correction for an address as pasted.
    pub fn synonym(&self, original: &str) -> Result<Option<String>, String> {
        let key = normalize_key(original);
        self.db
            .query_row(
                "SELECT corrected FROM synonyms WHERE original = ?1",
                params![key],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    // SaveSynonym remembers that the pasted text resolves to the corrected address.
    pub fn save_synonym(&self, original: &str, corrected: &str) -> Result<(), String> {
        self.db
            .execute(
                "INSERT INTO synonyms (original, corrected, display) VALUES (?1, ?2, ?3)
                 ON CONFLICT(original) DO UPDATE SET corrected = excluded.corrected,
                   display = excluded.display, updated_at = datetime('now')",
                params![normalize_key(original), corrected, original.trim()],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // UpdateSynonym changes the corrected text of a remembered clarification.
    pub fn update_synonym(&self, original: &str, corrected: &str) -> Result<(), String> {
        self.db
            .execute(
                "UPDATE synonyms SET corrected = ?1, updated_at = datetime('now') WHERE original = ?2",
                params![corrected, normalize_key(original)],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // DeleteSynonym forgets a remembered clarification.
    pub fn delete_synonym(&self, original: &str) -> Result<(), String> {
        self.db
            .execute(
                "DELETE FROM synonyms WHERE original = ?1",
                params![normalize_key(original)],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ListSynonyms returns all remembered clarifications, newest first.
    pub fn list_synonyms(&self) -> Result<Vec<Synonym>, String> {
        let mut stmt = self
            .db
            .prepare("SELECT original, display, corrected FROM synonyms ORDER BY updated_at DESC, original")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let original: String = r.get(0)?;
                let mut display: String = r.get(1)?;
                let corrected: String = r.get(2)?;
                if display.trim().is_empty() {
                    display = original.clone();
                }
                Ok(Synonym {
                    original,
                    display,
                    corrected,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    // CachedPoint returns a previously geocoded address.
    pub fn cached_point(&self, address: &str) -> Result<Option<Point>, String> {
        let key = normalize_key(address);
        self.db
            .query_row(
                "SELECT lat, lon, label, city, country, country_code, confident FROM geocache WHERE key = ?1",
                params![key],
                |r| {
                    Ok(Point {
                        lat: r.get(0)?,
                        lon: r.get(1)?,
                        label: r.get(2)?,
                        city: r.get(3)?,
                        country: r.get(4)?,
                        country_code: r.get(5)?,
                        confident: r.get::<_, i64>(6)? != 0,
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    // SavePoint caches a geocoding result.
    pub fn save_point(&self, address: &str, p: &Point) -> Result<(), String> {
        self.db
            .execute(
                "INSERT INTO geocache (key, lat, lon, label, city, country, country_code, confident)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(key) DO UPDATE SET lat = excluded.lat, lon = excluded.lon,
                   label = excluded.label, city = excluded.city, country = excluded.country,
                   country_code = excluded.country_code, confident = excluded.confident,
                   updated_at = datetime('now')",
                params![
                    normalize_key(address),
                    p.lat,
                    p.lon,
                    p.label,
                    p.city,
                    p.country,
                    p.country_code,
                    if p.confident { 1 } else { 0 },
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "routesort-store-test-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("route-sort.db")
    }

    #[test]
    fn geocache_dropped_on_version_change() {
        let path = temp_db("version");
        let s = Store::open(&path).unwrap();
        s.save_point(
            "Мира 1",
            &Point {
                lat: 1.0,
                lon: 2.0,
                ..Default::default()
            },
        )
        .unwrap();
        drop(s);

        let db = Connection::open(&path).unwrap();
        db.execute(
            "UPDATE meta SET value = '1' WHERE key = 'geocode_version'",
            [],
        )
        .unwrap();
        drop(db);

        let s2 = Store::open(&path).unwrap();
        assert!(s2.cached_point("Мира 1").unwrap().is_none());
    }

    #[test]
    fn geocache_keeps_confident_flag() {
        let path = temp_db("confident");
        let s = Store::open(&path).unwrap();
        let p = Point {
            lat: 48.1,
            lon: 37.2,
            label: "Титова проспект, 8а".into(),
            city: "Донецк".into(),
            confident: true,
            ..Default::default()
        };
        s.save_point("Титова 8а-17, Донецк", &p).unwrap();
        let got = s.cached_point("Титова 8а-17, Донецк").unwrap().unwrap();
        assert!(got.confident);
    }

    #[test]
    fn synonym_list_update_delete() {
        let path = temp_db("synonyms");
        let s = Store::open(&path).unwrap();
        s.save_synonym("Кутузова 25-14", "Кутузова 25, кв. 14")
            .unwrap();
        let list = s.list_synonyms().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].display, "Кутузова 25-14");
        assert_eq!(list[0].corrected, "Кутузова 25, кв. 14");

        s.update_synonym("Кутузова 25-14", "Панфилова 3").unwrap();
        let list = s.list_synonyms().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].corrected, "Панфилова 3");
        assert_eq!(list[0].display, "Кутузова 25-14");

        s.delete_synonym("Кутузова 25-14").unwrap();
        assert_eq!(s.list_synonyms().unwrap().len(), 0);
    }
}
