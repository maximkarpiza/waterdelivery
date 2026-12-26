package store

import (
	"database/sql"
	"os"
	"path/filepath"
	"strings"

	_ "modernc.org/sqlite"

	"waterdelivery/desktop/internal/routesort/models"
)

// Store keeps resolved addresses: user synonyms and the geocoding cache.
type Store struct {
	db *sql.DB
}

const schema = `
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
`

// geocodeVersion is bumped whenever the geocoding logic changes in a way that
// makes previously cached points wrong. The cache is dropped on mismatch.
const geocodeVersion = "4"

// migrate adds columns to databases created by older versions and drops cache
// rows that predate country tracking, so previously wrong points are re-resolved.
var migrate = []string{
	`ALTER TABLE geocache ADD COLUMN country_code TEXT NOT NULL DEFAULT ''`,
	`DELETE FROM geocache WHERE country_code = ''`,
	`ALTER TABLE synonyms ADD COLUMN display TEXT NOT NULL DEFAULT ''`,
	`ALTER TABLE geocache ADD COLUMN confident INTEGER NOT NULL DEFAULT 0`,
}

func Open(path string) (*Store, error) {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return nil, err
	}
	db, err := sql.Open("sqlite", path+"?_pragma=busy_timeout(5000)&_pragma=journal_mode(WAL)")
	if err != nil {
		return nil, err
	}
	if _, err := db.Exec(schema); err != nil {
		db.Close()
		return nil, err
	}
	for _, q := range migrate {
		if _, err := db.Exec(q); err != nil && !strings.Contains(err.Error(), "duplicate column") {
			db.Close()
			return nil, err
		}
	}
	if err := refreshCache(db); err != nil {
		db.Close()
		return nil, err
	}
	return &Store{db: db}, nil
}

// refreshCache drops geocoding results produced by an older geocoder version.
func refreshCache(db *sql.DB) error {
	var v string
	_ = db.QueryRow(`SELECT value FROM meta WHERE key = 'geocode_version'`).Scan(&v)
	if v == geocodeVersion {
		return nil
	}
	if _, err := db.Exec(`DELETE FROM geocache`); err != nil {
		return err
	}
	_, err := db.Exec(
		`INSERT INTO meta (key, value) VALUES ('geocode_version', ?)
		 ON CONFLICT(key) DO UPDATE SET value = excluded.value`,
		geocodeVersion,
	)
	return err
}

func (s *Store) Close() error {
	return s.db.Close()
}

// Synonym returns the user's correction for an address as pasted.
func (s *Store) Synonym(original string) (string, bool, error) {
	var corrected string
	err := s.db.QueryRow(
		`SELECT corrected FROM synonyms WHERE original = ?`,
		models.NormalizeKey(original),
	).Scan(&corrected)
	if err == sql.ErrNoRows {
		return "", false, nil
	}
	if err != nil {
		return "", false, err
	}
	return corrected, true, nil
}

// SaveSynonym remembers that the pasted text resolves to the corrected address.
func (s *Store) SaveSynonym(original, corrected string) error {
	_, err := s.db.Exec(
		`INSERT INTO synonyms (original, corrected, display) VALUES (?, ?, ?)
		 ON CONFLICT(original) DO UPDATE SET corrected = excluded.corrected, display = excluded.display, updated_at = datetime('now')`,
		models.NormalizeKey(original), corrected, strings.TrimSpace(original),
	)
	return err
}

// UpdateSynonym changes the corrected text of a remembered clarification and
// keeps the display form of the original.
func (s *Store) UpdateSynonym(original, corrected string) error {
	_, err := s.db.Exec(
		`UPDATE synonyms SET corrected = ?, updated_at = datetime('now') WHERE original = ?`,
		corrected, models.NormalizeKey(original),
	)
	return err
}

// DeleteSynonym forgets a remembered clarification.
func (s *Store) DeleteSynonym(original string) error {
	_, err := s.db.Exec(`DELETE FROM synonyms WHERE original = ?`, models.NormalizeKey(original))
	return err
}

// ListSynonyms returns all remembered clarifications, newest first.
func (s *Store) ListSynonyms() ([]models.Synonym, error) {
	rows, err := s.db.Query(
		`SELECT original, display, corrected FROM synonyms ORDER BY updated_at DESC, original`,
	)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]models.Synonym, 0)
	for rows.Next() {
		var sy models.Synonym
		if err := rows.Scan(&sy.Original, &sy.Display, &sy.Corrected); err != nil {
			return nil, err
		}
		if strings.TrimSpace(sy.Display) == "" {
			sy.Display = sy.Original
		}
		out = append(out, sy)
	}
	return out, rows.Err()
}

// CachedPoint returns a previously geocoded address.
func (s *Store) CachedPoint(address string) (*models.Point, bool, error) {
	var p models.Point
	err := s.db.QueryRow(
		`SELECT lat, lon, label, city, country, country_code, confident FROM geocache WHERE key = ?`,
		models.NormalizeKey(address),
	).Scan(&p.Lat, &p.Lon, &p.Label, &p.City, &p.Country, &p.CountryCode, &p.Confident)
	if err == sql.ErrNoRows {
		return nil, false, nil
	}
	if err != nil {
		return nil, false, err
	}
	return &p, true, nil
}

// SavePoint caches a geocoding result.
func (s *Store) SavePoint(address string, p models.Point) error {
	_, err := s.db.Exec(
		`INSERT INTO geocache (key, lat, lon, label, city, country, country_code, confident) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
		 ON CONFLICT(key) DO UPDATE SET lat = excluded.lat, lon = excluded.lon, label = excluded.label,
		   city = excluded.city, country = excluded.country, country_code = excluded.country_code,
		   confident = excluded.confident, updated_at = datetime('now')`,
		models.NormalizeKey(address), p.Lat, p.Lon, p.Label, p.City, p.Country, p.CountryCode, p.Confident,
	)
	return err
}
