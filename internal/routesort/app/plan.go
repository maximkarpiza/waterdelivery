package app

import (
	"context"
	"fmt"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"waterdelivery/desktop/internal/routesort/models"
	"waterdelivery/desktop/internal/routesort/osrm"
)

// PlanRun assigns as many orders as fit into one run and returns the rest.
// The frontend asks for the next run until nothing remains.
func (s *Service) PlanRun(req models.PlanRequest) models.PlanResult {
	s.mu.Lock()
	defer s.mu.Unlock()

	if req.Load <= 0 {
		return models.PlanResult{Message: "Укажи, сколько бутылей берём в рейс"}
	}
	entries := planEntries(req.Orders)
	if len(entries) == 0 {
		return models.PlanResult{Message: "Список адресов пуст"}
	}
	city := strings.TrimSpace(req.City)

	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)
	defer cancel()

	clusters := clusterEntries(entries, req.Overrides)
	clusterRes := s.resolveClusters(ctx, clusters, req.Overrides, city)
	s.alignClusterCountries(ctx, clusters, clusterRes, req.Overrides, city)
	for ci := range clusters {
		for _, m := range clusters[ci].members {
			entries[m].res = clusterRes[ci]
		}
	}

	// Addresses without an exact match are not routed on a guess: they are
	// listed for clarification, and the user corrects them with «уточнить».
	majorityCC := majorityCountryCode(clusterRes)
	clarifyRows := make([]models.SortRow, 0)
	clarify := 0
	for ci := range clusters {
		r := clusterRes[ci]
		note := ""
		switch {
		case r.point == nil:
			note = "Не найден — уточни адрес"
		case !r.point.Confident:
			label := r.point.Label
			if label == "" {
				label = clusters[ci].rep
			}
			note = "Нашли неточно: " + label + " — уточни точный адрес"
		case majorityCC != "" && r.point.CountryCode != "" && !strings.EqualFold(r.point.CountryCode, majorityCC):
			label := r.point.Label
			if label == "" {
				label = clusters[ci].rep
			}
			note = "Нашли в другой стране: " + label + " — уточни точный адрес"
		}
		if note == "" {
			continue
		}
		for _, m := range clusters[ci].members {
			entries[m].status = "clarify"
			entries[m].note = note
			e := entries[m]
			row := models.SortRow{
				Number:  e.number,
				Index:   e.row.Index,
				Extra:   e.extra,
				Address: e.row.Address,
				Query:   e.res.query,
				Qty:     e.row.Qty,
				Status:  "clarify",
				Note:    note,
			}
			if e.res.point != nil {
				row.Lat = e.res.point.Lat
				row.Lon = e.res.point.Lon
				row.Label = e.res.point.Label
			}
			clarifyRows = append(clarifyRows, row)
			clarify++
		}
	}
	clarifyMsg := ""
	if clarify > 0 {
		clarifyMsg = fmt.Sprintf(" Не найдено точно: %d адрес(ов) — уточни их и пересчитай рейс.", clarify)
	}

	radius := s.groupRadius
	if req.GroupRadius != nil {
		radius = clampGroupRadius(*req.GroupRadius)
	}
	if hasOrderPositions(entries) {
		return s.planPositionedRun(ctx, req, entries, clarifyRows, clarifyMsg, city, radius)
	}
	stops := groupStops(entries, float64(radius))
	if len(stops) == 0 {
		if len(clarifyRows) > 0 {
			return models.PlanResult{Rows: clarifyRows, Message: strings.TrimSpace(clarifyMsg)}
		}
		return models.PlanResult{Message: "Список адресов пуст"}
	}

	startRes, endRes, fail := s.resolveRunEnds(ctx, req, city, clarifyRows, clarifyMsg)
	if fail != nil {
		return *fail
	}

	capacity := req.Load
	inSet := make([]bool, len(stops))
	oversized := make([]string, 0)
	oversizedStop := make([]bool, len(stops))
	for si := range stops {
		q := stopQty(stops[si], entries)
		if q > capacity {
			oversizedStop[si] = true
			label := stops[si].point.Label
			if label == "" {
				label = entries[stops[si].entries[0]].row.Address
			}
			oversized = append(oversized, fmt.Sprintf("%s (%d бут.)", label, q))
		}
	}
	// Stops with the same street/place name that lie close to each other are
	// loaded and visited as one group, so they cannot scatter across a run.
	groupOf := namedStopGroups(stops, entries, nearbySameNameMeters)
	type cand struct {
		stops []int
		qty   int
		cost  float64
	}
	cands := make([]cand, 0, len(stops))
	for _, g := range groupOf {
		members := make([]int, 0, len(g))
		gq := 0
		for _, si := range g {
			if oversizedStop[si] {
				continue
			}
			members = append(members, si)
			gq += stopQty(stops[si], entries)
		}
		if len(members) == 0 {
			continue
		}
		if gq <= capacity {
			cost := metersBetween(*startRes.point, stops[members[0]].point)
			for _, si := range members[1:] {
				if d := metersBetween(*startRes.point, stops[si].point); d < cost {
					cost = d
				}
			}
			cands = append(cands, cand{stops: members, qty: gq, cost: cost})
			continue
		}
		// A group that cannot fit whole is split so the run never stalls.
		for _, si := range members {
			q := stopQty(stops[si], entries)
			cands = append(cands, cand{stops: []int{si}, qty: q, cost: metersBetween(*startRes.point, stops[si].point)})
		}
	}
	// The run prefers stops farther from the loading point until the load is
	// used up: addresses close to the loading point are cheaper to leave for a
	// later loading. A group of addresses at one point is never split: the
	// whole stop goes into this run or stays for the next.
	sort.SliceStable(cands, func(i, j int) bool { return cands[i].cost > cands[j].cost })

	used := 0
	included := make([]int, 0, len(cands))
	for _, c := range cands {
		if used+c.qty <= capacity {
			for _, si := range c.stops {
				included = append(included, si)
				inSet[si] = true
			}
			used += c.qty
		}
	}

	oversizedNote := ""
	if len(oversized) > 0 {
		oversizedNote = " Больше загрузки: " + strings.Join(oversized, ", ") + "."
	}

	if len(included) == 0 {
		return models.PlanResult{
			Start:     startRes.point,
			End:       endRes.point,
			Remaining: remainingOrders(stops, entries, inSet),
			Message:   fmt.Sprintf("В рейс на %d бутылей не влезло ни одного адреса", capacity) + oversizedNote,
		}
	}

	points := make([]models.Point, 0, len(included)+2)
	points = append(points, *startRes.point)
	for _, si := range included {
		points = append(points, stops[si].point)
	}
	points = append(points, *endRes.point)

	emitProgress(models.Progress{Stage: "route", Message: "Маршрут рейса"})
	order := make([]int, 0, len(points))
	var legs []osrm.Leg
	var geometry []models.LatLng
	tripNote := ""
	trip, err := s.osrm.FindTrip(ctx, points, false, "first", "last")
	if err == nil {
		order = trip.Order
		legs = trip.Legs
		geometry = trip.Geometry
	} else {
		tripNote = "Порядок без оптимизации: " + err.Error()
		for i := range points {
			order = append(order, i)
		}
		route, rerr := s.osrm.BuildRoute(ctx, points)
		if route != nil {
			legs = route.Legs
			geometry = route.Geometry
		} else if rerr != nil {
			tripNote += "; маршрут недоступен: " + rerr.Error()
		}
	}

	// OSRM optimises single points and may split a street/place into different
	// parts of the loop. Bring nearby same-name stops back together.
	seq := make([]int, 0, len(included))
	for _, pos := range order {
		if pos > 0 && pos < len(points)-1 {
			seq = append(seq, included[pos-1])
		}
	}
	grouped := keepNamedGroupsTogether(seq, groupOf)
	if !sameStopSeq(seq, grouped) {
		posIncluded := make(map[int]int, len(included))
		for i, si := range included {
			posIncluded[si] = i + 1
		}
		newOrder := make([]int, 0, len(points))
		newOrder = append(newOrder, 0)
		for _, si := range grouped {
			newOrder = append(newOrder, posIncluded[si])
		}
		newOrder = append(newOrder, len(points)-1)
		routePts := make([]models.Point, 0, len(newOrder))
		for _, pos := range newOrder {
			routePts = append(routePts, points[pos])
		}
		route, rerr := s.osrm.BuildRoute(ctx, routePts)
		if rerr == nil {
			order = newOrder
			legs = route.Legs
			geometry = route.Geometry
		} else {
			tripNote += " Не удалось перестроить маршрут: " + rerr.Error()
		}
	}

	result := models.PlanResult{
		Start:     startRes.point,
		End:       endRes.point,
		Remaining: remainingOrders(stops, entries, inSet),
		Geometry:  geometry,
	}
	for _, leg := range legs {
		result.TotalTime += leg.Duration
		result.TotalDist += leg.Distance
	}

	for rp, pos := range order {
		if pos <= 0 || pos >= len(points)-1 {
			continue
		}
		si := included[pos-1]
		st := stops[si]
		var legDur, legDist float64
		if rp-1 >= 0 && rp-1 < len(legs) {
			legDur = legs[rp-1].Duration
			legDist = legs[rp-1].Distance
		}
		for j, ei := range st.entries {
			e := entries[ei]
			row := models.SortRow{
				Number:  e.number,
				Index:   e.row.Index,
				Extra:   e.extra,
				Address: e.row.Address,
				Query:   e.res.query,
				Qty:     e.row.Qty,
				Lat:     e.res.point.Lat,
				Lon:     e.res.point.Lon,
				Label:   e.res.point.Label,
				Status:  "ok",
			}
			if j == 0 {
				row.LegDuration = legDur
				row.LegDistance = legDist
			} else {
				row.SameVisit = true
			}
			result.Rows = append(result.Rows, row)
		}
	}
	result.Rows = append(result.Rows, clarifyRows...)

	if n := len(result.Remaining); n > 0 {
		left := 0
		for _, o := range result.Remaining {
			left += o.Qty
		}
		result.Message = strings.TrimSpace(result.Message +
			fmt.Sprintf(" Осталось: %d адресов, %d бутылей.", n, left))
	}
	if oversizedNote != "" {
		result.Message = strings.TrimSpace(result.Message + oversizedNote)
	}
	if clarifyMsg != "" {
		result.Message = strings.TrimSpace(result.Message + clarifyMsg)
	}
	if tripNote != "" {
		result.Message = strings.TrimSpace(result.Message + " " + tripNote)
	}
	return result
}

func planEntries(orders []models.PlanOrder) []entry {
	entries := make([]entry, 0, len(orders))
	for _, o := range orders {
		addr := strings.TrimSpace(o.Address)
		if addr == "" {
			continue
		}
		qty := o.Qty
		if qty <= 0 {
			qty = 1
		}
		number := o.Number
		if number == "" {
			number = strconv.Itoa(o.Index)
		}
		entries = append(entries, entry{
			row: models.Row{
				Index:    o.Index,
				Position: o.Position,
				Address:  addr,
				Qty:      qty,
			},
			number: number,
			extra:  o.Extra,
		})
	}
	return entries
}

// resolveRunEnds resolves the run start and finish addresses for both the
// optimising and the positioned planner.
func (s *Service) resolveRunEnds(ctx context.Context, req models.PlanRequest, city string, clarifyRows []models.SortRow, clarifyMsg string) (resolved, resolved, *models.PlanResult) {
	startRes := s.resolve(ctx, req.Start, nil, city, "")
	if startRes.err != nil || startRes.point == nil {
		return startRes, resolved{}, &models.PlanResult{Message: "Не удалось найти начало рейса: " + resolveErr(startRes.err)}
	}
	if !startRes.point.Confident {
		return startRes, resolved{}, &models.PlanResult{
			Rows:    clarifyRows,
			Message: "Уточни начало рейса: нашли неточно «" + startRes.point.Label + "»" + clarifyMsg,
		}
	}
	endRes := startRes
	if strings.TrimSpace(req.End) != "" {
		endRes = s.resolve(ctx, req.End, nil, city, "")
		if endRes.err != nil || endRes.point == nil {
			return startRes, endRes, &models.PlanResult{Message: "Не удалось найти конец рейса: " + resolveErr(endRes.err)}
		}
		if !endRes.point.Confident {
			return startRes, endRes, &models.PlanResult{
				Rows:    clarifyRows,
				Message: "Уточни конец рейса: нашли неточно «" + endRes.point.Label + "»" + clarifyMsg,
			}
		}
	}
	return startRes, endRes, nil
}

// resolveClusters geocodes unique addresses in parallel.
func (s *Service) resolveClusters(ctx context.Context, clusters []addressCluster, overrides map[string]string, city string) []resolved {
	out := make([]resolved, len(clusters))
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
		wg       sync.WaitGroup
	)
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for {
				i := int(atomic.AddInt32(&next, 1)) - 1
				if i >= len(clusters) {
					return
				}
				out[i] = s.resolve(ctx, clusters[i].rep, overrides, city, "")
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
	return out
}

// majorityCountryCode returns the country code shared by at least half of the
// resolved points, or "" when the list has no clear country.
func majorityCountryCode(res []resolved) string {
	counts := map[string]int{}
	for _, r := range res {
		if r.point != nil && r.point.CountryCode != "" {
			counts[strings.ToLower(r.point.CountryCode)]++
		}
	}
	majority, best := "", 0
	for cc, n := range counts {
		if n > best {
			majority, best = cc, n
		}
	}
	if majority == "" || best*2 < len(res) {
		return ""
	}
	return majority
}

// alignClusterCountries re-resolves points that landed in another country than
// the majority of the list (e.g. Донецк in Russia instead of Ukraine).
func (s *Service) alignClusterCountries(ctx context.Context, clusters []addressCluster, res []resolved, overrides map[string]string, city string) {
	majority := majorityCountryCode(res)
	if majority == "" {
		return
	}
	for i := range res {
		p := res[i].point
		if p == nil || p.CountryCode == "" || strings.EqualFold(p.CountryCode, majority) {
			continue
		}
		r := s.resolve(ctx, clusters[i].rep, overrides, city, majority)
		if r.err == nil && r.point != nil && strings.EqualFold(r.point.CountryCode, majority) {
			res[i] = r
		}
	}
}

func stopQty(st stop, entries []entry) int {
	q := 0
	for _, ei := range st.entries {
		q += entries[ei].row.Qty
	}
	return q
}

func remainingOrders(stops []stop, entries []entry, included []bool) []models.PlanOrder {
	out := make([]models.PlanOrder, 0)
	for si := range stops {
		if included[si] {
			continue
		}
		for _, ei := range stops[si].entries {
			e := entries[ei]
			out = append(out, models.PlanOrder{
				Address:  e.row.Address,
				Qty:      e.row.Qty,
				Number:   e.number,
				Index:    e.row.Index,
				Extra:    e.extra,
				Position: e.row.Position,
			})
		}
	}
	return out
}

func resolveErr(err error) string {
	if err == nil {
		return "адрес не найден"
	}
	return err.Error()
}

// ReorderRun rebuilds a run for the order the user arranged by hand: stops
// stay where they are, but the legs, totals and the route line follow the new
// sequence without re-optimising it.
func (s *Service) ReorderRun(req models.ReorderRequest) models.PlanResult {
	s.mu.Lock()
	defer s.mu.Unlock()

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
	defer cancel()

	var routed, clarify []models.SortRow
	for _, r := range req.Rows {
		if r.Status == "clarify" {
			clarify = append(clarify, r)
			continue
		}
		routed = append(routed, r)
	}
	var res models.PlanResult
	if len(routed) == 0 {
		res.Rows = clarify
		res.Message = "В рейсе нет адресов для маршрута"
		return res
	}

	city := strings.TrimSpace(req.City)
	startRes := s.resolve(ctx, req.Start, nil, city, "")
	if startRes.err != nil || startRes.point == nil {
		res.Rows = append(routed, clarify...)
		res.Message = "Не удалось найти начало рейса: " + resolveErr(startRes.err)
		return res
	}
	endRes := startRes
	if strings.TrimSpace(req.End) != "" {
		endRes = s.resolve(ctx, req.End, nil, city, "")
		if endRes.err != nil || endRes.point == nil {
			res.Rows = append(routed, clarify...)
			res.Message = "Не удалось найти конец рейса: " + resolveErr(endRes.err)
			return res
		}
	}
	res.Start = startRes.point
	res.End = endRes.point

	radius := s.groupRadius
	if req.GroupRadius != nil {
		radius = clampGroupRadius(*req.GroupRadius)
	}
	limit := float64(radius)

	type rstop struct {
		point models.Point
		rows  []models.SortRow
	}
	stops := make([]rstop, 0, len(routed))
	for _, row := range routed {
		p := models.Point{Lat: row.Lat, Lon: row.Lon, Label: row.Label}
		if n := len(stops); n > 0 && metersBetween(stops[n-1].point, p) <= limit {
			stops[n-1].rows = append(stops[n-1].rows, row)
			continue
		}
		stops = append(stops, rstop{point: p, rows: []models.SortRow{row}})
	}

	points := make([]models.Point, 0, len(stops)+2)
	points = append(points, *startRes.point)
	for _, st := range stops {
		points = append(points, st.point)
	}
	points = append(points, *endRes.point)

	route, err := s.osrm.BuildRoute(ctx, points)
	for si, st := range stops {
		var legDur, legDist float64
		if err == nil && si < len(route.Legs) {
			legDur = route.Legs[si].Duration
			legDist = route.Legs[si].Distance
		}
		for j, row := range st.rows {
			row.LegDuration, row.LegDistance = 0, 0
			row.SameVisit = j > 0
			if j == 0 {
				row.LegDuration = legDur
				row.LegDistance = legDist
			}
			res.Rows = append(res.Rows, row)
		}
	}
	if err == nil {
		res.Geometry = route.Geometry
		for i := range route.Legs {
			if i <= len(stops) {
				res.TotalTime += route.Legs[i].Duration
				res.TotalDist += route.Legs[i].Distance
			}
		}
	} else {
		res.Message = "Маршрут по дорогам недоступен: " + err.Error()
	}
	res.Rows = append(res.Rows, clarify...)
	return res
}
