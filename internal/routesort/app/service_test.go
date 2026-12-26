package app

import (
	"testing"

	"waterdelivery/desktop/internal/routesort/models"
)

func TestNumberExtras(t *testing.T) {
	extras := []models.Extra{
		{Anchor: 10, Address: "Адрес А"},
		{Anchor: 2, Address: "Адрес Б"},
		{Anchor: 10, Address: "Адрес В"},
		{Anchor: 10, Address: "   "},
		{Anchor: 0, Address: "Адрес Г"},
		{Anchor: 5, Address: "Адрес Д"},
		{Anchor: 11, Address: "Мимо"},
	}
	got := numberExtras(extras, 10)
	want := []extraItem{
		{number: "10-2", address: "Адрес А"},
		{number: "2-2", address: "Адрес Б"},
		{number: "10-3", address: "Адрес В"},
		{number: "5-2", address: "Адрес Д"},
	}
	if len(got) != len(want) {
		t.Fatalf("want %d extras, got %d: %+v", len(want), len(got), got)
	}
	for i := range want {
		if got[i] != want[i] {
			t.Fatalf("extra %d: want %+v, got %+v", i, want[i], got[i])
		}
	}
}

func TestGroupStopsMergesSamePoint(t *testing.T) {
	p := &models.Point{Lat: 48.01, Lon: 37.8, City: "Донецк"}
	q := &models.Point{Lat: 48.02, Lon: 37.81, City: "Донецк"}
	// About 60 m from p.
	near := &models.Point{Lat: 48.0105, Lon: 37.80001, City: "Донецк"}
	entries := []entry{
		{row: models.Row{Index: 1, Address: "Мира 1"}, number: "1", res: resolved{point: p}},
		{row: models.Row{Index: 2, Address: "Мира 2"}, number: "2", res: resolved{point: q}},
		{row: models.Row{Index: 3, Address: "Мира 1"}, number: "3", res: resolved{point: p}},
		{row: models.Row{Index: 4, Address: "Мира 1а"}, number: "4", res: resolved{point: near}},
	}
	stops := groupStops(entries, 100)
	if len(stops) != 2 {
		t.Fatalf("want 2 stops, got %d: %+v", len(stops), stops)
	}
	if got := stops[0].entries; len(got) != 3 || got[0] != 0 || got[1] != 2 || got[2] != 3 {
		t.Fatalf("first stop entries = %v, want [0 2 3]", got)
	}
	if got := stops[1].entries; len(got) != 1 || got[0] != 1 {
		t.Fatalf("second stop entries = %v, want [1]", got)
	}
}

func TestGroupStopsKeepsFarPoints(t *testing.T) {
	a := &models.Point{Lat: 48.01, Lon: 37.8}
	// About 150 m east.
	b := &models.Point{Lat: 48.01, Lon: 37.80202}
	stops := groupStops([]entry{
		{res: resolved{point: a}},
		{res: resolved{point: b}},
	}, 100)
	if len(stops) != 2 {
		t.Fatalf("want 2 stops, got %d", len(stops))
	}
}

func TestCleanQuery(t *testing.T) {
	cases := map[string]string{
		"Соловьяненко 115а 405 Ап":  "Соловьяненко 115а",
		"Соловьяненко 115а 407 Ап":  "Соловьяненко 115а",
		"Артема 112-59 код 20":      "Артема 112-59 код 20",
		"кв 20 Заречная 112-59":     "Заречная 112-59",
		"Панфилова 21-101 7 корпус": "Панфилова 21-101 7 корпус",
	}
	for in, want := range cases {
		if got := cleanQuery(in); got != want {
			t.Errorf("cleanQuery(%q) = %q, want %q", in, got, want)
		}
	}
}

// "Кутузова 25-14" means house 25, apartment 14: the house-level query must
// go first so the geocoder finds the house, not a confused full string.
func TestQueryVariantsHouseFirst(t *testing.T) {
	cases := []struct {
		in   string
		want []string
	}{
		{"Кутузова 25-14", []string{"Кутузова 25", "Кутузова 25-14"}},
		{"Мира 3е-43", []string{"Мира 3е", "Мира 3е-43"}},
		{"Киевский 5в-93", []string{"Киевский 5в", "Киевский 5в-93"}},
		{"Артёма 159", []string{"Артёма 159"}},
	}
	for _, c := range cases {
		got := queryVariants(c.in)
		if len(got) != len(c.want) {
			t.Errorf("queryVariants(%q) = %q, want %q", c.in, got, c.want)
			continue
		}
		for i := range got {
			if got[i] != c.want[i] {
				t.Errorf("queryVariants(%q)[%d] = %q, want %q", c.in, i, got[i], c.want[i])
			}
		}
	}
}

func TestSameAddressText(t *testing.T) {
	cases := []struct {
		a, b string
		want bool
	}{
		{"Соловьяненко 115а 405 Ап", "Соловьяненко 115а 407 Ап", true},
		{"Куйб налог 510 Куйбышева 143а", "Куйб Налог 413", true},
		{"Куйб Налог 413", "Куйбышевская налоговая 204", true},
		{"Куйбышева 143а", "Куйб налог 510 Куйбышева 143а", true},
		{"Куйбышева 147-34", "Куйб налог 510 Куйбышева 143а", false},
		{"Мира 3е-43", "Мира 11а катюша", false},
		{"Киевский 35-45", "Киевский 18-56", false},
		{"Артёма 98-103", "Артёма 185а-134", false},
	}
	for _, c := range cases {
		if got := sameAddressText(c.a, c.b); got != c.want {
			t.Errorf("sameAddressText(%q, %q) = %v, want %v", c.a, c.b, got, c.want)
		}
	}
}

func TestClusterEntries(t *testing.T) {
	entries := []entry{
		{row: models.Row{Index: 1, Address: "Соловьяненко 115а 405 Ап"}},
		{row: models.Row{Index: 2, Address: "Соловьяненко 115а 407 Ап"}},
		{row: models.Row{Index: 3, Address: "Мира 3е-43"}},
		{row: models.Row{Index: 4, Address: "Куйб Налог 413"}},
		{row: models.Row{Index: 5, Address: "Куйб налог 510 Куйбышева 143а"}},
		{row: models.Row{Index: 6, Address: "Куйбышевская налоговая 204"}},
	}
	cs := clusterEntries(entries, nil)
	if len(cs) != 3 {
		t.Fatalf("want 3 clusters, got %d: %+v", len(cs), cs)
	}
	want := [][]int{{0, 1}, {2}, {3, 4, 5}}
	for i, w := range want {
		if len(cs[i].members) != len(w) {
			t.Fatalf("cluster %d members = %v, want %v", i, cs[i].members, w)
		}
		for j := range w {
			if cs[i].members[j] != w[j] {
				t.Fatalf("cluster %d members = %v, want %v", i, cs[i].members, w)
			}
		}
	}
	if cs[2].rep != "Куйб налог 510 Куйбышева 143а" {
		t.Fatalf("tax rep = %q", cs[2].rep)
	}
}

func TestHospitalCluster(t *testing.T) {
	entries := []entry{
		{row: models.Row{Index: 1, Address: "Вишневского Роддом 21 Каб."}},
		{row: models.Row{Index: 2, Address: "Вишневского Роддом Ординаторская просп. Панфилова, 3"}},
		{row: models.Row{Index: 3, Address: "Вишневского роддом 22к"}},
	}
	cs := clusterEntries(entries, nil)
	if len(cs) != 1 {
		t.Fatalf("want 1 cluster, got %d: %+v", len(cs), cs)
	}
	if len(cs[0].members) != 3 {
		t.Fatalf("members = %v", cs[0].members)
	}
}
