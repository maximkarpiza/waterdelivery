package app

import (
	"encoding/json"
	"math"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"reflect"
	"strconv"
	"strings"
	"testing"

	"waterdelivery/desktop/internal/routesort/geocode"
	"waterdelivery/desktop/internal/routesort/models"
	"waterdelivery/desktop/internal/routesort/osrm"
	"waterdelivery/desktop/internal/routesort/store"
)

func lineCostMatrix(values []float64) [][]float64 {
	n := len(values)
	mat := make([][]float64, n)
	for i := range mat {
		mat[i] = make([]float64, n)
		for j := range mat[i] {
			mat[i][j] = math.Abs(values[i] - values[j])
		}
	}
	return mat
}

func TestOrderWithInsertionsKeepsBaseOrder(t *testing.T) {
	// Nodes: start, base0..base3, end, added0, added1.
	// Base positions [1,2,2,3]: base1 and base2 are one visit and must not be
	// split by an inserted stop.
	values := []float64{0, 10, 20, 20, 40, 50, 25, 5}
	cost := lineCostMatrix(values)
	got := orderWithInsertions([]int{1, 2, 2, 3}, 2, cost)
	// added1 (x=5) before base0, added0 (x=25) after the position-2 pair.
	want := []int{5, 0, 1, 2, 4, 3}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("order = %v, want %v", got, want)
	}
}

func TestOrderWithInsertionsNoNewStops(t *testing.T) {
	values := []float64{0, 10, 20, 30}
	cost := lineCostMatrix(values)
	got := orderWithInsertions([]int{1, 2}, 0, cost)
	want := []int{0, 1}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("order = %v, want %v", got, want)
	}
}

func parseCoords(path, prefix string) [][2]float64 {
	s := strings.TrimPrefix(path, prefix)
	parts := strings.Split(s, ";")
	out := make([][2]float64, 0, len(parts))
	for _, p := range parts {
		ll := strings.Split(p, ",")
		if len(ll) != 2 {
			continue
		}
		lon, _ := strconv.ParseFloat(ll[0], 64)
		lat, _ := strconv.ParseFloat(ll[1], 64)
		out = append(out, [2]float64{lon, lat})
	}
	return out
}

func fakePlanOSRM(t *testing.T) *httptest.Server {
	t.Helper()
	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		switch {
		case strings.Contains(r.URL.Path, "/table/v1/driving/"):
			pts := parseCoords(r.URL.Path, "/table/v1/driving/")
			n := len(pts)
			durations := make([][]float64, n)
			for i := range durations {
				durations[i] = make([]float64, n)
				for j := range durations[i] {
					durations[i][j] = math.Abs(pts[i][0]-pts[j][0]) * 100000
				}
			}
			_ = json.NewEncoder(w).Encode(map[string]any{
				"code":      "Ok",
				"durations": durations,
			})
		case strings.Contains(r.URL.Path, "/route/v1/driving/"):
			pts := parseCoords(r.URL.Path, "/route/v1/driving/")
			legs := make([]map[string]float64, 0, len(pts)-1)
			for i := 0; i+1 < len(pts); i++ {
				d := math.Abs(pts[i][0]-pts[i+1][0]) * 100000
				legs = append(legs, map[string]float64{"duration": d, "distance": d * 10})
			}
			_ = json.NewEncoder(w).Encode(map[string]any{
				"code": "Ok",
				"routes": []map[string]any{{
					"geometry": map[string]any{"coordinates": pts},
					"legs":     legs,
				}},
			})
		default:
			http.NotFound(w, r)
		}
	}))
}

func newPositionedTestService(t *testing.T, srv *httptest.Server) *Service {
	t.Helper()
	st, err := store.Open(filepath.Join(t.TempDir(), "route-sort.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { st.Close() })
	svc := &Service{
		store:       st,
		geo:         &geocode.Client{},
		osrm:        &osrm.Client{Bases: []string{srv.URL}, HTTP: srv.Client()},
		groupRadius: 100,
	}
	add := func(addr string, x float64) {
		p := models.Point{
			Lat:         48,
			Lon:         37 + x*0.002,
			Label:       addr,
			City:        "Донецк",
			Country:     "Украина",
			CountryCode: "ua",
			Confident:   true,
		}
		if err := st.SavePoint(addr+", Донецк", p); err != nil {
			t.Fatal(err)
		}
	}
	add("Гараж", 0)
	add("Дом 10", 10)
	add("Дом 20", 20)
	add("Дом 20а", 21)
	add("Дом 30", 30)
	add("Дом 40", 40)
	add("Дом 50", 50)
	add("Новый 25", 25)
	add("Новый 5", 5)
	return svc
}

func positionedPlanOrders() []models.PlanOrder {
	mk := func(addr, number string, pos int) models.PlanOrder {
		return models.PlanOrder{Address: addr, Qty: 1, Number: number, Position: pos}
	}
	// Input lines are deliberately not sorted by position.
	return []models.PlanOrder{
		mk("Дом 40", "4", 3),
		mk("Дом 10", "1", 1),
		mk("Дом 20", "2", 2),
		mk("Дом 20а", "3", 2),
		mk("Новый 25", "5", 0),
		mk("Новый 5", "6", 0),
	}
}

func TestPlanPositionedInsertsNewAddresses(t *testing.T) {
	srv := fakePlanOSRM(t)
	defer srv.Close()
	svc := newPositionedTestService(t, srv)

	res := svc.PlanRun(models.PlanRequest{
		Orders: positionedPlanOrders(),
		Start:  "Гараж",
		End:    "Гараж",
		Load:   10,
		City:   "Донецк",
	})
	if res.Start == nil || res.End == nil {
		t.Fatalf("start/end not resolved: %+v", res)
	}
	if len(res.Remaining) != 0 {
		t.Fatalf("unexpected remaining: %+v", res.Remaining)
	}
	var got []string
	for _, r := range res.Rows {
		got = append(got, r.Address)
	}
	want := []string{"Новый 5", "Дом 10", "Дом 20", "Дом 20а", "Новый 25", "Дом 40"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("order = %v, want %v", got, want)
	}
	for i, r := range res.Rows {
		if r.Number != []string{"6", "1", "2", "3", "5", "4"}[i] {
			t.Fatalf("row %d number = %q", i, r.Number)
		}
	}
	if !strings.Contains(res.Message, "Встроено новых адресов: 2.") {
		t.Fatalf("message = %q", res.Message)
	}
	if res.Rows[2].SameVisit || res.Rows[3].SameVisit {
		t.Fatalf("split position-2 stops must stay separate: %+v", res.Rows)
	}
}

func TestPlanPositionedLeavesNewAddressesWhenNoRoom(t *testing.T) {
	srv := fakePlanOSRM(t)
	defer srv.Close()
	svc := newPositionedTestService(t, srv)

	res := svc.PlanRun(models.PlanRequest{
		Orders: positionedPlanOrders(),
		Start:  "Гараж",
		End:    "Гараж",
		Load:   4,
		City:   "Донецк",
	})
	var got []string
	for _, r := range res.Rows {
		got = append(got, r.Address)
	}
	want := []string{"Дом 10", "Дом 20", "Дом 20а", "Дом 40"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("order = %v, want %v", got, want)
	}
	if len(res.Remaining) != 2 {
		t.Fatalf("remaining = %+v, want 2 new addresses", res.Remaining)
	}
	if !strings.Contains(res.Message, "Осталось: 2 адресов, 2 бутылей.") {
		t.Fatalf("message = %q", res.Message)
	}
	if strings.Contains(res.Message, "Встроено") {
		t.Fatalf("should not claim insertion: %q", res.Message)
	}
	for _, o := range res.Remaining {
		if o.Position != 0 {
			t.Fatalf("new address position must stay empty: %+v", o)
		}
	}
}

func TestPlanPositionedPrefersFartherNewAddress(t *testing.T) {
	srv := fakePlanOSRM(t)
	defer srv.Close()
	svc := newPositionedTestService(t, srv)

	res := svc.PlanRun(models.PlanRequest{
		Orders: []models.PlanOrder{
			{Address: "Дом 40", Qty: 1, Number: "1", Position: 1},
			{Address: "Новый 25", Qty: 1, Number: "2", Position: 0},
			{Address: "Новый 5", Qty: 1, Number: "3", Position: 0},
		},
		Start: "Гараж",
		End:   "Гараж",
		Load:  2,
		City:  "Донецк",
	})
	got := map[string]bool{}
	for _, r := range res.Rows {
		got[r.Address] = true
	}
	if len(res.Rows) != 2 || !got["Дом 40"] || !got["Новый 25"] || got["Новый 5"] {
		t.Fatalf("must take the farther new address first, rows: %+v", res.Rows)
	}
	if len(res.Remaining) != 1 || res.Remaining[0].Address != "Новый 5" {
		t.Fatalf("near new address must stay for next loading: %+v", res.Remaining)
	}
	if !strings.Contains(res.Message, "Встроено новых адресов: 1.") ||
		!strings.Contains(res.Message, "Осталось: 1 адресов, 1 бутылей.") {
		t.Fatalf("message = %q", res.Message)
	}
}

func TestPlanRunPrefersFartherStopsFromLoading(t *testing.T) {
	srv := fakePlanOSRM(t)
	defer srv.Close()
	svc := newPositionedTestService(t, srv)

	res := svc.PlanRun(models.PlanRequest{
		Orders: []models.PlanOrder{
			{Address: "Дом 10", Qty: 2, Number: "1"},
			{Address: "Дом 30", Qty: 2, Number: "2"},
			{Address: "Дом 50", Qty: 2, Number: "3"},
		},
		Start: "Гараж",
		End:   "Гараж",
		Load:  4,
		City:  "Донецк",
	})
	got := map[string]bool{}
	for _, r := range res.Rows {
		got[r.Address] = true
	}
	if len(res.Rows) != 2 || !got["Дом 30"] || !got["Дом 50"] || got["Дом 10"] {
		t.Fatalf("must take stops farther from the loading point first, rows: %+v", res.Rows)
	}
	if len(res.Remaining) != 1 || res.Remaining[0].Address != "Дом 10" {
		t.Fatalf("near stop must remain for the next loading: %+v", res.Remaining)
	}
}
