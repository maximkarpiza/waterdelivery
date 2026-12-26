package app

import (
	"math"
	"os"
	"strings"
	"testing"

	"waterdelivery/desktop/internal/routesort/models"
)

func distMeters(a models.LatLng, lat, lon float64) float64 {
	const earthRadius = 6371000.0
	rad := func(d float64) float64 { return d * math.Pi / 180 }
	lat1, lat2 := rad(a.Lat), rad(lat)
	dLat, dLon := rad(lat-a.Lat), rad(lon-a.Lon)
	h := math.Sin(dLat/2)*math.Sin(dLat/2) + math.Cos(lat1)*math.Cos(lat2)*math.Sin(dLon/2)*math.Sin(dLon/2)
	return 2 * earthRadius * math.Asin(math.Sqrt(h))
}

// TestSortWithDepot checks that a route with a loading point starts and ends
// at that point. Skipped unless ROUTESORT_NET=1.
func TestSortWithDepot(t *testing.T) {
	if os.Getenv("ROUTESORT_NET") == "" {
		t.Skip("set ROUTESORT_NET=1 to run against public services")
	}
	svc, err := New(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer svc.store.Close()

	text := strings.Join([]string{
		"Мира 3е-43",
		"Артема 108-5",
		"Артема 116а-94",
		"Университетская 116-38",
		"Университетская 105-56",
		"Лавренева 3",
		"18 партсъезда 50",
		"Будапештская 4-14",
		"Благовещенская 1-9",
		"Бакинских 111-18",
		"Кутузова 25-14",
		"Розы 80-27",
	}, "\n")

	res := svc.Sort(models.SortRequest{
		Text:   text,
		City:   "Донецк",
		Depot:  "Артёма 1",
		Extras: []models.Extra{{Anchor: 3, Address: "Панфилова 21-101"}},
	})
	if res.Garbage {
		t.Fatalf("unexpected garbage: %s", res.Message)
	}
	if res.Depot == nil {
		t.Fatalf("depot was not resolved: %s", res.Message)
	}
	// ReturnToDepot defaults to true, so the route with a depot is a closed
	// loop that starts and ends at the depot.
	if !res.Circular {
		t.Fatalf("route with a depot must be a loop by default: %s", res.Message)
	}
	if len(res.Numbers) != 12 {
		t.Fatalf("want 12 numbers, got %d (%s)", len(res.Numbers), res.Message)
	}
	if len(res.ExtraNumbers) != 1 || res.ExtraNumbers[0] != "3-2" {
		t.Fatalf("want extra [3-2], got %v", res.ExtraNumbers)
	}
	if len(res.Geometry) < 2 {
		t.Fatalf("route geometry is missing")
	}

	// OSRM snaps coordinates to the nearest road; a 50 m tolerance covers the
	// snap while still proving the route really starts and ends at the depot.
	first := res.Geometry[0]
	last := res.Geometry[len(res.Geometry)-1]
	if d := distMeters(first, res.Depot.Lat, res.Depot.Lon); d > 50 {
		t.Fatalf("route starts %.0f m away from the depot", d)
	}
	if d := distMeters(last, res.Depot.Lat, res.Depot.Lon); d > 50 {
		t.Fatalf("route ends %.0f m away from the depot", d)
	}
	if d := distMeters(first, last.Lat, last.Lon); d > 1 {
		t.Fatalf("route is not a loop: start and end differ by %.1f m", d)
	}
	if res.Rows[0].LegDuration <= 0 {
		t.Fatalf("first leg from the depot must take time, got %.1f", res.Rows[0].LegDuration)
	}

	t.Logf("depot=%s (%.5f,%.5f)", res.Depot.Label, res.Depot.Lat, res.Depot.Lon)
	t.Logf("start=%.5f,%.5f end=%.5f,%.5f", first.Lat, first.Lon, last.Lat, last.Lon)
	t.Logf("numbers=%v extra=%v time=%.0fs dist=%.0fm", res.Numbers, res.ExtraNumbers, res.TotalTime, res.TotalDist)
	for i, r := range res.Rows {
		t.Logf("%2d. %-4s %-40q leg=%.0fs/%.0fm", i+1, r.Number, r.Address, r.LegDuration, r.LegDistance)
	}
}
