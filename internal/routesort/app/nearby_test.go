package app

import (
	"testing"

	"waterdelivery/desktop/internal/routesort/models"
)

func TestNearbyNamedStopsStayTogether(t *testing.T) {
	pVishn := models.Point{Lat: 48.0234525, Lon: 37.785701}
	pFar := models.Point{Lat: 48.0249757, Lon: 37.7933438}
	pOther := models.Point{Lat: 48.02128, Lon: 37.78830}
	entries := []entry{
		{row: models.Row{Address: "Вишн. Дет. Инф. Реаним."}},
		{row: models.Row{Address: "Порт-артурная 119"}},
		{row: models.Row{Address: "Вишневского роддом 5э лаборатория"}},
		{row: models.Row{Address: "Мира 1"}},
	}
	stops := []stop{
		{point: pVishn, entries: []int{0}},
		{point: pOther, entries: []int{1}},
		{point: pFar, entries: []int{2}},
		{point: pOther, entries: []int{3}},
	}
	groups := namedStopGroups(stops, entries, nearbySameNameMeters)
	got := keepNamedGroupsTogether([]int{0, 1, 2, 3}, groups)
	want := []int{0, 2, 1, 3}
	if !sameStopSeq(got, want) {
		t.Fatalf("visit order = %v, want %v (groups %v)", got, want, groups)
	}
}

func TestNamedStopsDoNotGroupUnrelated(t *testing.T) {
	near := models.Point{Lat: 48.01, Lon: 37.8}
	// Same street name but about 1.5 km apart.
	far := models.Point{Lat: 48.023, Lon: 37.8}
	// Different street, same area.
	other := models.Point{Lat: 48.0101, Lon: 37.8001}
	entries := []entry{
		{row: models.Row{Address: "Куйбышева 211"}},
		{row: models.Row{Address: "Куйбышева 250"}},
		{row: models.Row{Address: "Церетели 14"}},
	}
	stops := []stop{
		{point: near, entries: []int{0}},
		{point: far, entries: []int{1}},
		{point: other, entries: []int{2}},
	}
	groups := namedStopGroups(stops, entries, nearbySameNameMeters)
	for _, g := range groups {
		if len(g) != 1 {
			t.Fatalf("unexpected group %v", g)
		}
	}
}
