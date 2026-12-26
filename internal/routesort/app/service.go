package app

import (
	"context"
	"errors"
	"fmt"
	"math"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/wailsapp/wails/v3/pkg/application"

	"waterdelivery/desktop/internal/routesort/geocode"
	"waterdelivery/desktop/internal/routesort/models"
	"waterdelivery/desktop/internal/routesort/osrm"
	"waterdelivery/desktop/internal/routesort/parser"
	"waterdelivery/desktop/internal/routesort/store"
	"waterdelivery/desktop/internal/routesort/tsp"
)

const userAgent = "RouteSort/0.1 (address route sorter)"

// Service is the Wails service exposed to the frontend.
type Service struct {
	store         *store.Store
	geo           *geocode.Client
	osrm          *osrm.Client
	settingsPath  string
	groupRadius   int
	returnToDepot bool
	places        []string
	// bias is the last point that resolved successfully; suggestions are
	// biased towards it so «Донецк» means the city the user actually works in.
	bias *models.Point
	mu   sync.Mutex
}

func New(dataDir string) (*Service, error) {
	st, err := store.Open(filepath.Join(dataDir, "route-sort.db"))
	if err != nil {
		return nil, err
	}
	cfg := loadSettings(dataDir)
	geo := geocode.New(userAgent)
	geo.GeoapifyKey = cfg.GeoapifyKey
	return &Service{
		store:         st,
		geo:           geo,
		osrm:          osrm.New(userAgent),
		settingsPath:  settingsFilePath(dataDir),
		groupRadius:   cfg.GroupRadius,
		returnToDepot: cfg.ReturnToDepot,
		places:        cfg.Places,
	}, nil
}

func (s *Service) Close() error {
	if s.store == nil {
		return nil
	}
	return s.store.Close()
}

// emitProgress sends RouteSort progress events to the Wails frontend.
func emitProgress(p models.Progress) {
	if a := application.Get(); a != nil {
		a.Event.Emit("sort-progress", p)
	}
}

// Paste returns the clipboard text.
func (s *Service) Paste() string {
	a := application.Get()
	if a == nil || a.Clipboard == nil {
		return ""
	}
	text, _ := a.Clipboard.Text()
	return text
}

// CopyText puts text into the clipboard.
func (s *Service) CopyText(text string) bool {
	a := application.Get()
	if a == nil || a.Clipboard == nil {
		return false
	}
	return a.Clipboard.SetText(text)
}

// Preview parses pasted text without geocoding.
func (s *Service) Preview(text string) models.PreviewResult {
	rows := parser.Parse(text)
	res := models.PreviewResult{Rows: rows, TotalLines: len(rows)}
	for _, r := range rows {
		if r.Empty {
			res.EmptyCount++
		} else {
			res.AddressCount++
		}
	}
	return res
}

// ListSynonyms returns the address clarifications remembered by the app.
func (s *Service) ListSynonyms() ([]models.Synonym, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.store.ListSynonyms()
}

// SaveSynonym remembers a user clarification of an address.
func (s *Service) SaveSynonym(original, corrected string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.store.SaveSynonym(original, corrected)
}

// UpdateSynonym changes the corrected text of a remembered clarification.
func (s *Service) UpdateSynonym(original, corrected string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.store.UpdateSynonym(original, corrected)
}

// DeleteSynonym forgets a remembered clarification.
func (s *Service) DeleteSynonym(original string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.store.DeleteSynonym(original)
}

// Suggest offers address candidates for the «уточнить» dialog. The list is
// biased towards the last point the user resolved, and noisy input
// ("Артема 112-59 код 20") is retried in simplified spellings.
func (s *Service) Suggest(text, city string) ([]models.Point, error) {
	s.mu.Lock()
	bias := s.bias
	s.mu.Unlock()
	ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
	defer cancel()
	return s.suggestByVariants(ctx, text, strings.TrimSpace(city), bias, false)
}

// SuggestFast answers with Photon only, for a quick first pick list.
func (s *Service) SuggestFast(text, city string) ([]models.Point, error) {
	s.mu.Lock()
	bias := s.bias
	s.mu.Unlock()
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	return s.suggestByVariants(ctx, text, strings.TrimSpace(city), bias, true)
}

// suggestByVariants asks the geocoder for each spelling in turn and stops at
// the first one that finds something: variants run one after another so a
// keystroke never turns into a burst of parallel requests.
func (s *Service) suggestByVariants(ctx context.Context, text, city string, bias *models.Point, photonOnly bool) ([]models.Point, error) {
	variants := suggestQueryVariants(text)
	if len(variants) == 0 {
		return nil, nil
	}
	var lastErr error
	for _, v := range variants {
		var (
			pts []models.Point
			err error
		)
		if photonOnly {
			pts, err = s.geo.SuggestPhoton(ctx, v, city, bias, 8)
		} else {
			pts, err = s.geo.SuggestNear(ctx, v, city, bias, 8)
		}
		if err == nil && len(pts) > 0 {
			return pts, nil
		}
		if err != nil {
			// The service is unreachable; other spellings will not help.
			lastErr = err
			break
		}
		if ctx.Err() != nil {
			break
		}
	}
	return nil, lastErr
}

type extraItem struct {
	number  string
	address string
}

// numberExtras attaches extra addresses to source lines: the first address
// after line 10 becomes "10-2", the second "10-3".
func numberExtras(extras []models.Extra, totalLines int) []extraItem {
	out := make([]extraItem, 0, len(extras))
	counts := map[int]int{}
	for _, ex := range extras {
		addr := strings.TrimSpace(ex.Address)
		if addr == "" || ex.Anchor < 1 || ex.Anchor > totalLines {
			continue
		}
		counts[ex.Anchor]++
		out = append(out, extraItem{
			number:  fmt.Sprintf("%d-%d", ex.Anchor, counts[ex.Anchor]+1),
			address: addr,
		})
	}
	return out
}

func withCity(q, city string) string {
	if city == "" {
		return q
	}
	if strings.Contains(models.NormalizeKey(q), models.NormalizeKey(city)) {
		return q
	}
	return q + ", " + city
}

type resolved struct {
	query string
	point *models.Point
	err   error
}

func (s *Service) resolve(ctx context.Context, pasted string, overrides map[string]string, city, countryCode string) resolved {
	base := pasted
	if ov, ok := overrides[pasted]; ok && strings.TrimSpace(ov) != "" {
		base = strings.TrimSpace(ov)
	} else if syn, ok, err := s.store.Synonym(pasted); err == nil && ok {
		base = syn
	}

	// queryVariants puts the house-level expansion first when the address
	// carries a house-apartment suffix ("Кутузова 25-14" = house 25, кв 14);
	// the exact pasted text goes first otherwise.
	bases := queryVariants(base)
	if !containsFold(bases, strings.TrimSpace(base)) {
		bases = append([]string{strings.TrimSpace(base)}, bases...)
	}
	queries := make([]string, len(bases))
	for i, b := range bases {
		queries[i] = withCity(b, city)
	}
	expected := city
	if expected == "" {
		expected = geocode.ExpectedCity(queries[0])
	}

	if countryCode == "" {
		for i, q := range queries {
			if p, ok, err := s.store.CachedPoint(q); err == nil && ok && geocode.CityMatches(p.City, expected) {
				if i > 0 && bases[i] != pasted {
					s.saveAutoSynonym(pasted, bases[i])
				}
				s.bias = p
				return resolved{query: q, point: p}
			}
		}
	}

	p, idx, err := s.geo.GeocodeVariants(ctx, queries, city, countryCode)
	if err != nil {
		return resolved{query: queries[0], err: err}
	}
	if idx < 0 || idx >= len(queries) {
		idx = 0
	}
	query := queries[idx]
	_ = s.store.SavePoint(query, *p)
	if bases[idx] != pasted {
		s.saveAutoSynonym(pasted, bases[idx])
	}
	s.bias = p
	return resolved{query: query, point: p}
}

// saveAutoSynonym remembers a variant match, but never overwrites a synonym
// the user set by hand.
func (s *Service) saveAutoSynonym(pasted, base string) {
	if _, has, err := s.store.Synonym(pasted); err == nil && has {
		return
	}
	_ = s.store.SaveSynonym(pasted, base)
}

func containsFold(ss []string, s string) bool {
	for _, v := range ss {
		if strings.EqualFold(v, s) {
			return true
		}
	}
	return false
}

type entry struct {
	row    models.Row
	number string
	extra  bool
	res    resolved
	status string
	note   string
}

func (s *Service) tableResult(entries []entry, message string) models.SortResult {
	res := models.SortResult{Message: message}
	for _, e := range entries {
		row := models.SortRow{
			Number:  e.number,
			Index:   e.row.Index,
			Extra:   e.extra,
			Address: e.row.Address,
			Query:   e.res.query,
			Status:  e.status,
			Note:    e.note,
		}
		if e.res.point != nil {
			row.Lat = e.res.point.Lat
			row.Lon = e.res.point.Lon
			row.Label = e.res.point.Label
		}
		res.Rows = append(res.Rows, row)
	}
	return res
}

// Sort geocodes the pasted addresses, builds the time matrix and returns the
// optimal visit order.
func (s *Service) Sort(req models.SortRequest) models.SortResult {
	s.mu.Lock()
	defer s.mu.Unlock()

	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)
	defer cancel()

	rows := parser.Parse(req.Text)
	active := parser.NonEmpty(rows)
	if len(active) == 0 {
		return models.SortResult{Message: "Список адресов пуст — вставь адреса из буфера обмена"}
	}
	city := strings.TrimSpace(req.City)

	extras := numberExtras(req.Extras, len(rows))
	entries := make([]entry, 0, len(active)+len(extras))
	for _, row := range active {
		entries = append(entries, entry{row: row, number: strconv.Itoa(row.Index)})
	}
	for _, ex := range extras {
		entries = append(entries, entry{row: models.Row{Address: ex.address}, number: ex.number, extra: true})
	}

	unresolved, notFound, networkErr := 0, 0, 0
	var firstErr error

	// Identical or similar addresses become one query, so each place is
	// geocoded once and office/room numbers cannot create extra stops.
	clusters := clusterEntries(entries, req.Overrides)

	workers := 1
	if s.geo.GeoapifyKey != "" {
		workers = 5
	}
	if workers > len(clusters) {
		workers = len(clusters)
	}
	var (
		next     int32
		done     int32
		progress sync.Mutex
	)
	clusterRes := make([]resolved, len(clusters))
	var wg sync.WaitGroup
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for {
				i := int(atomic.AddInt32(&next, 1)) - 1
				if i >= len(clusters) {
					return
				}
				clusterRes[i] = s.resolve(ctx, clusters[i].rep, req.Overrides, city, "")
				n := int(atomic.AddInt32(&done, 1))
				progress.Lock()
				emitProgress(models.Progress{
					Stage:   "geocode",
					Done:    n,
					Total:   len(clusters),
					Message: fmt.Sprintf("Геокодинг: %d из %d", n, len(clusters)),
				})
				progress.Unlock()
			}
		}()
	}
	wg.Wait()

	for ci := range clusters {
		for _, m := range clusters[ci].members {
			entries[m].res = clusterRes[ci]
		}
	}

	for i := range entries {
		entries[i].status = "ok"
		if r := entries[i].res; r.err != nil {
			entries[i].status = "unresolved"
			unresolved++
			if errors.Is(r.err, geocode.ErrNotFound) {
				notFound++
			} else {
				networkErr++
				if firstErr == nil {
					firstErr = r.err
				}
			}
		}
	}

	if unresolved > 0 && unresolved == len(entries) && notFound == len(entries) && len(entries) >= 3 {
		return models.SortResult{Garbage: true, Message: "Это не адреса — скопируй заново"}
	}
	if unresolved > 0 {
		msg := fmt.Sprintf("Не удалось распознать %d адрес(ов) — уточни их", unresolved)
		if networkErr > 0 && firstErr != nil {
			msg = "Геокодер недоступен: " + firstErr.Error()
		}
		return s.tableResult(entries, msg)
	}

	majorityCountry := ""
	if cc, _, best := countryMajority(entries); cc != "" && best*2 >= len(entries) {
		majorityCountry = cc
		for i := range entries {
			p := entries[i].res.point
			if p == nil || p.CountryCode == "" || strings.EqualFold(p.CountryCode, majorityCountry) {
				continue
			}
			r := s.resolve(ctx, entries[i].row.Address, req.Overrides, city, majorityCountry)
			if r.err == nil && r.point != nil && strings.EqualFold(r.point.CountryCode, majorityCountry) {
				entries[i].res = r
			}
		}
	}

	// Same rule as PlanRun: no exact match, no route. The address is listed
	// for clarification instead of being guessed.
	clarify := 0
	for i := range entries {
		p := entries[i].res.point
		if p == nil {
			continue
		}
		note := ""
		if !p.Confident {
			note = "Нашли неточно: " + p.Label + " — уточни точный адрес"
		} else if majorityCountry != "" && p.CountryCode != "" && !strings.EqualFold(p.CountryCode, majorityCountry) {
			note = "Нашли в другой стране: " + p.Label + " — уточни точный адрес"
		}
		if note == "" {
			continue
		}
		entries[i].status = "clarify"
		entries[i].note = note
		clarify++
	}
	if clarify > 0 {
		return s.tableResult(entries, fmt.Sprintf("Не найдено точно: %d адрес(ов) — уточни их", clarify))
	}

	var depot *models.Point
	if strings.TrimSpace(req.Depot) != "" {
		emitProgress(models.Progress{Stage: "geocode", Message: "Геокодинг точки загрузки"})
		r := s.resolve(ctx, req.Depot, nil, city, majorityCountry)
		if r.err != nil || r.point == nil {
			return s.tableResult(entries, "Не удалось распознать точку загрузки: "+resolveErr(r.err))
		}
		if !r.point.Confident {
			return s.tableResult(entries, "Точку загрузки найдено неточно — уточни адрес")
		}
		depot = r.point
	}

	// Flag addresses that clearly resolve to another city than the majority.
	cityCount := map[string]int{}
	cityName := map[string]string{}
	for _, e := range entries {
		if e.res.point == nil || e.res.point.City == "" {
			continue
		}
		k := models.NormalizeKey(e.res.point.City)
		cityCount[k]++
		if _, ok := cityName[k]; !ok {
			cityName[k] = e.res.point.City
		}
	}
	majority, best := "", 0
	for city, n := range cityCount {
		if n > best {
			majority, best = city, n
		}
	}
	suspicious := 0
	if majority != "" && best*2 >= len(entries) {
		for i := range entries {
			p := entries[i].res.point
			if p == nil || p.City == "" || models.NormalizeKey(p.City) == majority {
				continue
			}
			entries[i].status = "suspicious"
			entries[i].note = fmt.Sprintf("Город: %s, ожидался %s", p.City, cityName[majority])
			suspicious++
		}
	}

	// Identical or very close coordinates are one stop on the route: they must
	// be delivered together, not split to the start and the end.
	radius := s.groupRadius
	if req.GroupRadius != nil {
		radius = clampGroupRadius(*req.GroupRadius)
	}
	stops := groupStops(entries, float64(radius))
	nodes := make([]models.Point, 0, len(stops)+1)
	if depot != nil {
		nodes = append(nodes, *depot)
	}
	for _, st := range stops {
		nodes = append(nodes, st.point)
	}

	roundtrip := s.returnToDepot
	if req.ReturnToDepot != nil {
		roundtrip = *req.ReturnToDepot
	}

	if len(nodes) == 1 {
		p := nodes[0]
		res := models.SortResult{
			Numbers:   []int{},
			Geometry:  []models.LatLng{{Lat: p.Lat, Lon: p.Lon}},
			Circular:  roundtrip,
			Roundtrip: roundtrip,
		}
		for _, st := range stops {
			for _, i := range st.entries {
				e := entries[i]
				res.Rows = append(res.Rows, models.SortRow{
					Number: e.number, Index: e.row.Index, Extra: e.extra,
					Address: e.row.Address, Query: e.res.query,
					Lat: p.Lat, Lon: p.Lon, Label: p.Label, Status: e.status, Note: e.note,
				})
				if e.extra {
					res.ExtraNumbers = append(res.ExtraNumbers, e.number)
				} else {
					res.Numbers = append(res.Numbers, e.row.Index)
				}
			}
		}
		return res
	}

	stopOffset := 0
	if depot != nil {
		stopOffset = 1
	}
	result := models.SortResult{
		Depot:     depot,
		Circular:  roundtrip,
		Roundtrip: roundtrip,
	}

	var (
		order    []int // stops in visit order
		legs     []osrm.Leg
		geometry []models.LatLng
		tour     []int // nodes in visit order, for the fallback
		routeErr error
	)

	emitProgress(models.Progress{Stage: "route", Message: "Маршрут по дорогам"})
	trip, tripErr := s.osrm.FindTrip(ctx, nodes, roundtrip, "first", "any")
	if tripErr == nil {
		if roundtrip && depot != nil {
			trip = rotateToDepot(trip)
		}
		nodesInTrip := trip.Order
		if stopOffset == 1 && len(nodesInTrip) > 0 && nodesInTrip[0] == 0 {
			nodesInTrip = nodesInTrip[1:]
		}
		for _, ni := range nodesInTrip {
			order = append(order, ni-stopOffset)
		}
		legs = trip.Legs
		geometry = trip.Geometry
	} else {
		emitProgress(models.Progress{Stage: "table", Message: "Матрица времени по дорогам"})
		durations, err := s.osrm.TableDurations(ctx, nodes)
		if err != nil {
			return s.tableResult(entries, "Не удалось построить матрицу времени: "+err.Error())
		}
		for i := range durations {
			for j := range durations[i] {
				if i != j && durations[i][j] <= 0 {
					durations[i][j] = 1e9
				}
			}
		}
		if roundtrip {
			tour = tsp.Solve(durations)
		} else {
			tour = tsp.SolvePath(durations, 0)
		}
		for _, ni := range tour[stopOffset:] {
			order = append(order, ni-stopOffset)
		}

		routePts := make([]models.Point, 0, len(nodes)+1)
		for _, ni := range tour {
			routePts = append(routePts, nodes[ni])
		}
		if roundtrip {
			routePts = append(routePts, nodes[tour[0]])
		}
		route, err := s.osrm.BuildRoute(ctx, routePts)
		if err == nil {
			legs = route.Legs
			geometry = route.Geometry
		}
		routeErr = err
		if len(legs) == 0 {
			for i := 0; i+1 < len(routePts); i++ {
				result.TotalTime += durations[indexOf(nodes, routePts[i])][indexOf(nodes, routePts[i+1])]
			}
			result.Message = "Маршрут по дорогам недоступен — показаны только точки."
			if routeErr != nil {
				result.Message += " " + routeErr.Error()
			}
		}
	}

	result.Geometry = geometry

	for pos, node := range order {
		st := stops[node]
		tripPos := pos + stopOffset
		legIdx := tripPos - 1
		if legIdx < 0 && roundtrip {
			legIdx = len(legs) - 1
		}
		var legDur, legDist float64
		if legIdx >= 0 && legIdx < len(legs) {
			legDur = legs[legIdx].Duration
			legDist = legs[legIdx].Distance
		}

		for j, ei := range st.entries {
			e := entries[ei]
			row := models.SortRow{
				Number:  e.number,
				Index:   e.row.Index,
				Extra:   e.extra,
				Address: e.row.Address,
				Query:   e.res.query,
				Lat:     e.res.point.Lat,
				Lon:     e.res.point.Lon,
				Label:   e.res.point.Label,
				Status:  e.status,
				Note:    e.note,
			}
			if j == 0 {
				row.LegDuration = legDur
				row.LegDistance = legDist
			}
			if e.extra {
				result.ExtraNumbers = append(result.ExtraNumbers, e.number)
			} else {
				result.Numbers = append(result.Numbers, e.row.Index)
			}
			result.Rows = append(result.Rows, row)
		}
	}

	for _, leg := range legs {
		result.TotalTime += leg.Duration
		result.TotalDist += leg.Distance
	}

	if len(stops) == 1 && depot != nil {
		result.Message = strings.TrimSpace(result.Message + " Все адреса в одной точке — маршрут только туда и обратно.")
	}

	if suspicious > 0 {
		result.Message = strings.TrimSpace(result.Message + fmt.Sprintf(" %d адрес(ов) в другом городе — проверь карту.", suspicious))
	}
	emitProgress(models.Progress{Stage: "done", Message: "Готово"})
	return result
}

type stop struct {
	point   models.Point
	entries []int
}

// groupStops merges entries whose points are within radius metres of an
// already created stop.
func groupStops(entries []entry, radius float64) []stop {
	stops := make([]stop, 0, len(entries))
	for i := range entries {
		p := entries[i].res.point
		if p == nil || entries[i].status == "clarify" {
			continue
		}
		merged := false
		for si := range stops {
			if metersBetween(stops[si].point, *p) <= radius {
				stops[si].entries = append(stops[si].entries, i)
				merged = true
				break
			}
		}
		if !merged {
			stops = append(stops, stop{point: *p, entries: []int{i}})
		}
	}
	return stops
}

// metersBetween is an equirectangular approximation, plenty accurate at the
// distances used for stop grouping.
func metersBetween(a, b models.Point) float64 {
	dy := (b.Lat - a.Lat) * 110540
	dx := (b.Lon - a.Lon) * 111320 * math.Cos(a.Lat*math.Pi/180)
	return math.Hypot(dx, dy)
}

// rotateToDepot moves the depot (node 0) to the front of a closed cycle and
// rotates the legs with it, so rows can start after the depot.
func rotateToDepot(t *osrm.Trip) *osrm.Trip {
	if len(t.Order) == 0 || t.Order[0] == 0 {
		return t
	}
	k := -1
	for i, n := range t.Order {
		if n == 0 {
			k = i
			break
		}
	}
	if k <= 0 {
		return t
	}
	ord := make([]int, 0, len(t.Order))
	ord = append(ord, t.Order[k:]...)
	ord = append(ord, t.Order[:k]...)
	t.Order = ord
	if len(t.Legs) == len(t.Order) {
		legs := make([]osrm.Leg, 0, len(t.Legs))
		legs = append(legs, t.Legs[k:]...)
		legs = append(legs, t.Legs[:k]...)
		t.Legs = legs
	}
	return t
}

type addressCluster struct {
	members []int
	rep     string
}

// clusterEntries groups pasted addresses that describe the same place before
// geocoding, so office numbers like "405 Ап" or "налог 510" cannot split one
// address into several stops.
func clusterEntries(entries []entry, overrides map[string]string) []addressCluster {
	cs := make([]addressCluster, 0, len(entries))
	for i := range entries {
		addr := entries[i].row.Address
		merged := false
		for ci := range cs {
			if sameAddressText(cs[ci].rep, addr) {
				cs[ci].members = append(cs[ci].members, i)
				if addressScore(addr) > addressScore(cs[ci].rep) {
					cs[ci].rep = addr
				}
				merged = true
				break
			}
		}
		if !merged {
			cs = append(cs, addressCluster{members: []int{i}, rep: addr})
		}
	}
	// A user correction always wins as the query for the whole cluster.
	for ci := range cs {
		for _, m := range cs[ci].members {
			if ov := strings.TrimSpace(overrides[entries[m].row.Address]); ov != "" {
				cs[ci].rep = ov
				break
			}
		}
	}
	return cs
}

func indexOf(pts []models.Point, p models.Point) int {
	for i, q := range pts {
		if q.Lat == p.Lat && q.Lon == p.Lon {
			return i
		}
	}
	return 0
}

// countryMajority returns the most common country code among resolved points
// together with its display name and how many points carry it.
func countryMajority(entries []entry) (code, name string, count int) {
	counts := map[string]int{}
	names := map[string]string{}
	for _, e := range entries {
		p := e.res.point
		if p == nil || p.CountryCode == "" {
			continue
		}
		cc := strings.ToLower(p.CountryCode)
		counts[cc]++
		if _, ok := names[cc]; !ok {
			names[cc] = p.Country
		}
	}
	for cc, n := range counts {
		if n > count {
			code, name, count = cc, names[cc], n
		}
	}
	return code, name, count
}
