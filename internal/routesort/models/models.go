package models

import "strings"

// Row is one line of the pasted text.
type Row struct {
	Index    int    `json:"index"`              // 1-based line number in the pasted text
	Position int    `json:"position,omitempty"` // route position from the first column, 0 = new address
	Address  string `json:"address"`            // trimmed address text
	Qty      int    `json:"qty"`                // bottles for this address
	Empty    bool   `json:"empty"`
}

// Point is a resolved coordinate.
type Point struct {
	Lat         float64 `json:"lat"`
	Lon         float64 `json:"lon"`
	Label       string  `json:"label"`
	City        string  `json:"city"`
	Country     string  `json:"country"`
	CountryCode string  `json:"countryCode"` // ISO 3166-1 alpha-2, lowercase
	// Confident reports an exact match (city and house confirmed). Best-effort
	// fallbacks leave it false so the route asks for the exact address instead.
	Confident bool `json:"confident,omitempty"`
}

// LatLng is a map polyline vertex.
type LatLng struct {
	Lat float64 `json:"lat"`
	Lon float64 `json:"lon"`
}

// PreviewResult describes the parsed pasted text before geocoding.
type PreviewResult struct {
	Rows         []Row `json:"rows"`
	TotalLines   int   `json:"totalLines"`
	EmptyCount   int   `json:"emptyCount"`
	AddressCount int   `json:"addressCount"`
}

// SortRow is a row in the sorted result table.
type SortRow struct {
	Number      string  `json:"number"` // display number: "12" or "10-2"
	Index       int     `json:"index"`  // original 1-based line number, 0 for extras
	Extra       bool    `json:"extra"`
	Address     string  `json:"address"` // as pasted
	Query       string  `json:"query"`   // address actually geocoded
	Qty         int     `json:"qty"`     // bottles
	Lat         float64 `json:"lat"`
	Lon         float64 `json:"lon"`
	Label       string  `json:"label"`
	Status      string  `json:"status"` // ok | unresolved | suspicious | clarify
	Note        string  `json:"note"`
	LegDuration float64 `json:"legDuration"` // seconds from the previous point
	LegDistance float64 `json:"legDistance"` // meters from the previous point
	// SameVisit marks an address that shares one visit with the previous one
	// (the geocoder placed them within the grouping radius), so it carries no
	// leg of its own.
	SameVisit bool `json:"sameVisit,omitempty"`
}

// Extra is an address the user adds after a source line.
type Extra struct {
	Anchor  int    `json:"anchor"`  // 1-based source line the address follows
	Address string `json:"address"` // extra address
}

// SortRequest is the input of Service.Sort.
type SortRequest struct {
	Text          string            `json:"text"`
	Depot         string            `json:"depot"`
	City          string            `json:"city"`        // appended to addresses without a city
	Overrides     map[string]string `json:"overrides"`   // original text -> corrected address
	Extras        []Extra           `json:"extras"`      // extra addresses with sub-numbers
	GroupRadius   *int              `json:"groupRadius"` // metres; 0 merges only identical points
	ReturnToDepot *bool             `json:"returnToDepot"`
}

// Settings are persisted next to the database and are not part of the repo.
type Settings struct {
	GeoapifyKey   string   `json:"geoapifyKey"`
	GroupRadius   int      `json:"groupRadius"` // metres
	ReturnToDepot bool     `json:"returnToDepot"`
	Places        []string `json:"places"` // addresses that can start or finish a run
}

// PlanOrder is one address to deliver in a run.
type PlanOrder struct {
	Address  string `json:"address"`
	Qty      int    `json:"qty"`
	Number   string `json:"number"` // display number: "12" or "10-2"
	Index    int    `json:"index"`  // original 1-based line, 0 for extras
	Extra    bool   `json:"extra"`
	Position int    `json:"position,omitempty"` // desired route position, 0 = insert automatically
}

// PlanRequest describes one run: where it starts and ends and how many bottles
// it carries.
type PlanRequest struct {
	Orders      []PlanOrder       `json:"orders"`
	Start       string            `json:"start"`
	End         string            `json:"end"`
	Load        int               `json:"load"`
	City        string            `json:"city"`
	Overrides   map[string]string `json:"overrides"`
	GroupRadius *int              `json:"groupRadius"`
}

// ReorderRequest is a run whose stop order was changed by hand.
type ReorderRequest struct {
	Rows        []SortRow         `json:"rows"` // run rows in the new visit order
	Start       string            `json:"start"`
	End         string            `json:"end"`
	City        string            `json:"city"`
	Overrides   map[string]string `json:"overrides"`
	GroupRadius *int              `json:"groupRadius"`
}

// PlanResult is one planned run plus the orders that did not fit.
type PlanResult struct {
	Start     *Point      `json:"start"`
	End       *Point      `json:"end"`
	Rows      []SortRow   `json:"rows"`
	Remaining []PlanOrder `json:"remaining"`
	TotalTime float64     `json:"totalTime"`
	TotalDist float64     `json:"totalDist"`
	Geometry  []LatLng    `json:"geometry"`
	Message   string      `json:"message"`
}

// SortResult is the output of Service.Sort.
type SortResult struct {
	Numbers      []int     `json:"numbers"`      // 1-based line numbers in visit order
	ExtraNumbers []string  `json:"extraNumbers"` // extra-address numbers in visit order
	Rows         []SortRow `json:"rows"`         // sorted visit order
	TotalTime    float64   `json:"totalTime"`
	TotalDist    float64   `json:"totalDist"`
	Geometry     []LatLng  `json:"geometry"`
	Depot        *Point    `json:"depot"`
	Circular     bool      `json:"circular"`
	Roundtrip    bool      `json:"roundtrip"`
	Garbage      bool      `json:"garbage"`
	Message      string    `json:"message"`
}

// Progress is emitted on the "sort-progress" event.
type Progress struct {
	Stage   string `json:"stage"`
	Done    int    `json:"done"`
	Total   int    `json:"total"`
	Message string `json:"message"`
}

// Synonym is a remembered address clarification: the address as pasted maps to
// the corrected text used for geocoding.
type Synonym struct {
	Original  string `json:"original"`  // normalized lookup key
	Display   string `json:"display"`   // as pasted, when known
	Corrected string `json:"corrected"` // geocoding text
}

// NormalizeKey collapses an address to a stable lookup key.
func NormalizeKey(s string) string {
	s = strings.Join(strings.Fields(strings.ToLower(strings.TrimSpace(s))), " ")
	s = strings.TrimSuffix(s, ".")
	return s
}
