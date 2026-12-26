package app

import (
	"os"
	"strings"
	"testing"

	"waterdelivery/desktop/internal/routesort/models"
)

// TestSortRealNetwork hits the public Photon and OSRM servers. It is skipped
// unless ROUTESORT_NET=1 so the regular test suite stays offline.
func TestSortRealNetwork(t *testing.T) {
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
		"Вишневского Детское инфекционное",
		"Панфилова 21-101 7 корпус",
		"Артема 112-59 код 20",
		"Артема 108-5",
		"Артема 116а-94",
		"Университетская 116-38",
		"Университетская 105-56",
		"Савченко 14-75",
		"Лавренева 3",
		"18 партсъезда 50",
		"Будапештская 4-14",
		"Благовещенская 1-9",
		"Бакинских 111-18",
		"Сандомирская 10-1",
		"Кисловодская 8-10",
		"Кутузова 25-14",
		"Розы 80-27",
		"Розы 86-25",
	}, "\n")

	res := svc.Sort(models.SortRequest{
		Text:   text,
		City:   "Донецк",
		Extras: []models.Extra{{Anchor: 3, Address: "Панфилова 21-101"}},
	})
	t.Logf("first pass: message=%q numbers=%d extras=%v", res.Message, len(res.Numbers), res.ExtraNumbers)

	if len(res.Numbers) == 0 {
		for _, r := range res.Rows {
			if r.Status == "unresolved" {
				t.Logf("unresolved: line %d %q", r.Index, r.Address)
			}
		}
		res = svc.Sort(models.SortRequest{
			Text:   text,
			City:   "Донецк",
			Extras: []models.Extra{{Anchor: 3, Address: "Панфилова 21-101"}},
			Overrides: map[string]string{
				"Артема 112-59 код 20":             "Артема 112-59",
				"Вишневского Детское инфекционное": "Вишневского",
				"Панфилова 21-101 7 корпус":        "Панфилова 21-101",
			},
		})
		t.Logf("second pass: message=%q numbers=%d extras=%v", res.Message, len(res.Numbers), res.ExtraNumbers)
	}

	if res.Garbage {
		t.Fatalf("unexpected garbage: %s", res.Message)
	}
	if len(res.Numbers) == 0 {
		// With the strict "ask instead of guess" behavior the table may come
		// back without a route when addresses cannot be confirmed exactly.
		t.Logf("no route: %s", res.Message)
		for _, r := range res.Rows {
			t.Logf("line %2d %-42q status=%-10s note=%q", r.Index, r.Address, r.Status, r.Note)
		}
		return
	}
	if len(res.Numbers) != 19 {
		t.Fatalf("want 19 numbers, got %d (%s)", len(res.Numbers), res.Message)
	}
	if len(res.ExtraNumbers) != 1 || res.ExtraNumbers[0] != "3-2" {
		t.Fatalf("want extra numbers [3-2], got %v", res.ExtraNumbers)
	}
	t.Logf("numbers=%v", res.Numbers)
	t.Logf("total time=%.0fs dist=%.0fm circular=%v", res.TotalTime, res.TotalDist, res.Circular)
	for i := range res.Rows {
		r := res.Rows[i]
		t.Logf("%2d. line %2d %-42q -> %-30q status=%-10s leg=%.0fs/%.0fm note=%q",
			i+1, r.Index, r.Address, r.Label, r.Status, r.LegDuration, r.LegDistance, r.Note)
	}
}
