package osrm

import (
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"reflect"
	"testing"

	"waterdelivery/desktop/internal/routesort/models"
)

// OSRM lists waypoints in input order and waypoint_index is the visit
// position; Order must map each visit position back to the index in the input
// points, the way every caller (plan.go, rotateToDepot, Sort) reads it.
func TestFindTripOrderVisitPosToInputIdx(t *testing.T) {
	// Input point 0 is visited 3rd, point 1 is visited 1st, point 2 is visited
	// 2nd: visit order is 1, 2, 0.
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprint(w, `{"code":"Ok",`+
			`"waypoints":[`+
			`{"hint":"a","waypoint_index":2,"location":[37.9,48],"distance":1},`+
			`{"hint":"a","waypoint_index":0,"location":[37.8,48],"distance":1},`+
			`{"hint":"a","waypoint_index":1,"location":[37.82,48],"distance":1}],`+
			`"trips":[{"geometry":{"coordinates":[[37.8,48],[37.9,48],[37.82,48]]},`+
			`"legs":[{"duration":10,"distance":100},{"duration":20,"distance":200}]}]}`)
	}))
	defer srv.Close()

	c := &Client{Bases: []string{srv.URL}, HTTP: srv.Client()}
	pts := []models.Point{
		{Lat: 48.00, Lon: 37.80},
		{Lat: 48.00, Lon: 37.82},
		{Lat: 48.00, Lon: 37.90},
	}
	trip, err := c.FindTrip(context.Background(), pts, false, "first", "last")
	if err != nil {
		t.Fatal(err)
	}
	if want := []int{1, 2, 0}; !reflect.DeepEqual(trip.Order, want) {
		t.Fatalf("Order = %v, want %v", trip.Order, want)
	}
	if len(trip.Legs) != 2 {
		t.Fatalf("legs = %d, want 2", len(trip.Legs))
	}
}
