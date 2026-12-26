package store

import (
	"database/sql"
	"path/filepath"
	"testing"

	_ "modernc.org/sqlite"

	"waterdelivery/desktop/internal/routesort/models"
)

func TestGeocacheDroppedOnVersionChange(t *testing.T) {
	path := filepath.Join(t.TempDir(), "route-sort.db")
	s, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	if err := s.SavePoint("Мира 1", models.Point{Lat: 1, Lon: 2}); err != nil {
		t.Fatal(err)
	}
	s.Close()

	db, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := db.Exec(`UPDATE meta SET value = '1' WHERE key = 'geocode_version'`); err != nil {
		t.Fatal(err)
	}
	db.Close()

	s2, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer s2.Close()
	if _, ok, err := s2.CachedPoint("Мира 1"); err != nil || ok {
		t.Fatalf("cache row survived version change: ok=%v err=%v", ok, err)
	}
}

func TestGeocacheKeepsConfidentFlag(t *testing.T) {
	s, err := Open(filepath.Join(t.TempDir(), "route-sort.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer s.Close()

	p := models.Point{Lat: 48.1, Lon: 37.2, Label: "Титова проспект, 8а", City: "Донецк", Confident: true}
	if err := s.SavePoint("Титова 8а-17, Донецк", p); err != nil {
		t.Fatal(err)
	}
	got, ok, err := s.CachedPoint("Титова 8а-17, Донецк")
	if err != nil || !ok {
		t.Fatalf("cache miss: ok=%v err=%v", ok, err)
	}
	if !got.Confident {
		t.Fatal("confident flag lost on cache round-trip")
	}
}

func TestSynonymListUpdateDelete(t *testing.T) {
	s, err := Open(filepath.Join(t.TempDir(), "route-sort.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer s.Close()

	if err := s.SaveSynonym("Кутузова 25-14", "Кутузова 25, кв. 14"); err != nil {
		t.Fatal(err)
	}
	list, err := s.ListSynonyms()
	if err != nil {
		t.Fatal(err)
	}
	if len(list) != 1 {
		t.Fatalf("want 1 synonym, got %d", len(list))
	}
	if list[0].Display != "Кутузова 25-14" || list[0].Corrected != "Кутузова 25, кв. 14" {
		t.Fatalf("unexpected synonym: %+v", list[0])
	}

	if err := s.UpdateSynonym("Кутузова 25-14", "Панфилова 3"); err != nil {
		t.Fatal(err)
	}
	list, err = s.ListSynonyms()
	if err != nil {
		t.Fatal(err)
	}
	if len(list) != 1 || list[0].Corrected != "Панфилова 3" {
		t.Fatalf("update failed: %+v", list)
	}
	if list[0].Display != "Кутузова 25-14" {
		t.Fatalf("update lost the display form: %+v", list[0])
	}

	if err := s.DeleteSynonym("Кутузова 25-14"); err != nil {
		t.Fatal(err)
	}
	list, err = s.ListSynonyms()
	if err != nil {
		t.Fatal(err)
	}
	if len(list) != 0 {
		t.Fatalf("want 0 synonyms after delete, got %d", len(list))
	}
}
