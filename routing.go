package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"sort"
	"strconv"
	"strings"
	"time"
)

// PlanOrder — заказ, участвующий в рейсе (и элемент остатка).
type PlanOrder struct {
	ID      string  `json:"id,omitempty"`
	Address string  `json:"address"`
	Qty     int     `json:"qty"`
	Number  string  `json:"number,omitempty"`
	IsOrg   bool    `json:"isOrg"`
	Status  string  `json:"status,omitempty"`
	Note    string  `json:"note,omitempty"`
	Lat     float64 `json:"lat,omitempty"`
	Lon     float64 `json:"lon,omitempty"`
	Label   string  `json:"label,omitempty"`
}

// PlanRow — строка маршрута рейса в порядке объезда.
type PlanRow struct {
	ID          string  `json:"id,omitempty"`
	Number      string  `json:"number"`
	Address     string  `json:"address"`
	Query       string  `json:"query,omitempty"`
	Qty         int     `json:"qty"`
	Lat         float64 `json:"lat"`
	Lon         float64 `json:"lon"`
	Label       string  `json:"label"`
	Status      string  `json:"status"` // ok | clarify
	Note        string  `json:"note,omitempty"`
	LegDuration float64 `json:"legDuration"`
	LegDistance float64 `json:"legDistance"`
	SameVisit   bool    `json:"sameVisit,omitempty"`
	IsOrg       bool    `json:"isOrg"`
	ETA         string  `json:"eta"`
}

// PlanResult — ответ POST /api/route/plan (один рейс за вызов).
type PlanResult struct {
	OK        bool        `json:"ok"`
	Start     *Point      `json:"start,omitempty"`
	End       *Point      `json:"end,omitempty"`
	Rows      []PlanRow   `json:"rows"`
	Remaining []PlanOrder `json:"remaining"`
	TotalTime float64     `json:"totalTime"`
	TotalDist float64     `json:"totalDist"`
	Geometry  []LatLng    `json:"geometry"`
	Message   string      `json:"message"`
}

// PlanRequest — тело POST /api/route/plan.
type PlanRequest struct {
	Date        string      `json:"date"`
	CourierID   string      `json:"courierId"`
	Start       string      `json:"start"`
	End         string      `json:"end"`
	Load        int         `json:"load"`
	City        string      `json:"city"`
	OrderIDs    []string    `json:"orderIds"`
	StartTime   string      `json:"startTime"`
	Remaining   []PlanOrder `json:"remaining"`
	GroupRadius *int        `json:"groupRadius"`
}

// PlanInput — вход планировщика (без привязки к HTTP/БД).
type PlanInput struct {
	Orders      []PlanOrder
	Start       string
	End         string
	Load        int
	City        string
	StartTime   string
	GroupRadius *float64
}

// RoutePlanner строит один рейс: геокодинг, группировка, отбор по загрузке,
// порядок объезда с учётом приоритета организаций.
type RoutePlanner struct {
	Geo         GeoResolver
	Router      RouteRouter
	ServiceMin  int
	GroupRadius float64
}

const (
	defaultServiceMin = 10
	defaultRadius     = 100.0
	orgOrderPenalty   = 120.0 // штраф за каждую домашнюю точку перед организацией
)

type planEntry struct {
	order  PlanOrder
	qty    int
	number string
	query  string
	point  *Point
	status string // ok | clarify
	note   string
}

type addressCluster struct {
	members []int
	rep     string
}

type planStop struct {
	point   Point
	entries []int
	qty     int
}

type candStop struct {
	point   Point
	entries []int
	qty     int
	cost    float64
}

type stopEval struct {
	org bool
}

func failPlan(msg string) PlanResult {
	return PlanResult{OK: false, Message: msg, Rows: []PlanRow{}, Remaining: []PlanOrder{}, Geometry: []LatLng{}}
}

// Plan строит один рейс и возвращает остаток заказов для следующего вызова.
func (p *RoutePlanner) Plan(ctx context.Context, in PlanInput) PlanResult {
	if in.Load <= 0 {
		r := failPlan("Укажи, сколько бутылей берём в рейс")
		return r
	}
	entries := make([]planEntry, 0, len(in.Orders))
	for i, o := range in.Orders {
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
			number = strconv.Itoa(i + 1)
		}
		entries = append(entries, planEntry{order: o, qty: qty, number: number, status: "ok"})
	}
	if len(entries) == 0 {
		return failPlan("Список адресов пуст")
	}
	city := strings.TrimSpace(in.City)
	serviceMin := p.ServiceMin
	if serviceMin <= 0 {
		serviceMin = defaultServiceMin
	}
	serviceSec := float64(serviceMin * 60)
	radius := p.GroupRadius
	if radius <= 0 {
		radius = defaultRadius
	}
	startSec := 9 * 60 * 60
	if v, ok := parseHM(in.StartTime); ok {
		startSec = v
	}

	// 1. Кластеризация похожих адресов до геокодинга.
	clusters := clusterEntries(entries)
	for ci := range clusters {
		pt, query, err := p.resolve(ctx, clusters[ci].rep, city)
		_ = err
		for _, m := range clusters[ci].members {
			entries[m].point = pt
			entries[m].query = query
		}
	}

	// 2. Неуверенные и ненайденные адреса не маршрутизируем — в «уточнить».
	clarifyRows := make([]PlanRow, 0)
	clarifyCount := 0
	for i := range entries {
		e := &entries[i]
		if e.point == nil {
			e.status = "clarify"
			e.note = "не найден — уточни адрес"
		} else if !e.point.Confident {
			label := e.point.Label
			if label == "" {
				label = e.order.Address
			}
			e.status = "clarify"
			e.note = "нашли неточно: " + label + " — уточни точный адрес"
		}
		if e.status != "clarify" {
			continue
		}
		row := PlanRow{
			ID: e.order.ID, Number: e.number, Address: e.order.Address,
			Query: e.query, Qty: e.qty, Status: "clarify", Note: e.note,
			IsOrg: e.order.IsOrg,
		}
		if e.point != nil {
			row.Lat = e.point.Lat
			row.Lon = e.point.Lon
			row.Label = e.point.Label
		}
		clarifyRows = append(clarifyRows, row)
		clarifyCount++
	}
	clarifyMsg := ""
	if clarifyCount > 0 {
		clarifyMsg = fmt.Sprintf(" Не найдено точно: %d адрес(ов) — уточни их и пересчитай рейс.", clarifyCount)
	}

	// 3. Точки ближе радиуса — один останов.
	stops := groupPlanStops(entries, radius)

	// 4. Начало и конец рейса.
	startPt, _, startErr := p.resolve(ctx, strings.TrimSpace(in.Start), city)
	if startErr != nil || startPt == nil {
		return PlanResult{
			OK: false, Rows: clarifyRows, Remaining: []PlanOrder{}, Geometry: []LatLng{},
			Message: "Не удалось найти начало рейса: " + resolveErrText(startErr) + clarifyMsg,
		}
	}
	if !startPt.Confident {
		return PlanResult{
			OK: false, Rows: clarifyRows, Remaining: []PlanOrder{}, Geometry: []LatLng{},
			Message: "Уточни начало рейса: нашли неточно «" + startPt.Label + "»" + clarifyMsg,
		}
	}
	endPt := startPt
	if strings.TrimSpace(in.End) != "" {
		ep, _, eerr := p.resolve(ctx, strings.TrimSpace(in.End), city)
		if eerr != nil || ep == nil {
			return PlanResult{
				OK: false, Rows: clarifyRows, Remaining: []PlanOrder{}, Geometry: []LatLng{},
				Message: "Не удалось найти конец рейса: " + resolveErrText(eerr) + clarifyMsg,
			}
		}
		if !ep.Confident {
			return PlanResult{
				OK: false, Rows: clarifyRows, Remaining: []PlanOrder{}, Geometry: []LatLng{},
				Message: "Уточни конец рейса: нашли неточно «" + ep.Label + "»" + clarifyMsg,
			}
		}
		endPt = ep
	}

	// 5. Отбор остановов в рейс по удалённости от старта, пока хватает загрузки.
	capacity := in.Load
	oversized := []string{}
	oversizedEntries := map[int]bool{}
	cands := make([]candStop, 0, len(stops))
	for _, st := range stops {
		if st.qty <= capacity {
			cands = append(cands, candStop{
				point: st.point, entries: st.entries, qty: st.qty,
				cost: metersBetween(*startPt, st.point),
			})
			continue
		}
		// Группа не влезает целиком — делим её по заказам.
		for _, ei := range st.entries {
			q := entries[ei].qty
			if q > capacity {
				oversizedEntries[ei] = true
				label := entries[ei].order.Address
				if entries[ei].point != nil && entries[ei].point.Label != "" {
					label = entries[ei].point.Label
				}
				oversized = append(oversized, fmt.Sprintf("%s (%d бут.)", label, q))
				continue
			}
			cands = append(cands, candStop{
				point: *entries[ei].point, entries: []int{ei}, qty: q,
				cost: metersBetween(*startPt, *entries[ei].point),
			})
		}
	}
	sort.SliceStable(cands, func(i, j int) bool { return cands[i].cost < cands[j].cost })

	used := 0
	selected := make([]candStop, 0, len(cands))
	includedEntry := map[int]bool{}
	for _, c := range cands {
		if used+c.qty <= capacity {
			selected = append(selected, c)
			used += c.qty
			for _, ei := range c.entries {
				includedEntry[ei] = true
			}
		}
	}

	remaining := make([]PlanOrder, 0)
	for i := range entries {
		e := entries[i]
		if e.status == "clarify" || includedEntry[i] {
			continue
		}
		o := e.order
		o.Qty = e.qty
		o.Number = e.number
		if e.point != nil {
			o.Lat, o.Lon, o.Label = e.point.Lat, e.point.Lon, e.point.Label
		}
		if oversizedEntries[i] {
			o.Status = "overload"
			o.Note = "больше загрузки"
		}
		remaining = append(remaining, o)
	}
	oversizedNote := ""
	if len(oversized) > 0 {
		oversizedNote = " Больше загрузки: " + strings.Join(oversized, ", ") + "."
	}

	if len(selected) == 0 {
		msg := fmt.Sprintf("В рейс на %d бутылей не влезло ни одного адреса", capacity) + oversizedNote + clarifyMsg
		return PlanResult{
			OK: true, Start: startPt, End: endPt,
			Rows: clarifyRows, Remaining: remaining, Geometry: []LatLng{},
			Message: strings.TrimSpace(msg),
		}
	}

	// 6. Маршрут по дорогам: /trip, иначе /table + TSP, геометрия /route.
	m := len(selected)
	points := make([]Point, 0, m+2)
	points = append(points, *startPt)
	for _, st := range selected {
		points = append(points, st.point)
	}
	points = append(points, *endPt)
	endNode := m + 1

	var (
		trip      *Trip
		tripErr   error
		tableErr  error
		dur       [][]float64
		legs      []Leg
		geometry  []LatLng
		baseSeq   []int
		routeNote string
		tripOK    bool
	)

	if p.Router != nil {
		trip, tripErr = p.Router.FindTrip(ctx, points, false, "first", "last")
		if tripErr == nil && trip != nil && len(trip.Order) == len(points) {
			seq := make([]int, 0, m)
			valid := true
			for _, pos := range trip.Order {
				if pos > 0 && pos < endNode {
					seq = append(seq, pos-1)
				}
			}
			if len(seq) != m {
				valid = false
			}
			for _, si := range seq {
				if si < 0 || si >= m {
					valid = false
				}
			}
			if valid {
				baseSeq = seq
				legs = append([]Leg{}, trip.Legs...)
				geometry = append([]LatLng{}, trip.Geometry...)
				tripOK = true
			}
		}

		if mat, err := p.Router.TableDurations(ctx, points); err == nil && len(mat) == len(points) {
			ok := true
			clean := make([][]float64, len(mat))
			for i := range mat {
				if len(mat[i]) != len(points) {
					ok = false
					break
				}
				clean[i] = append([]float64{}, mat[i]...)
				for j := range clean[i] {
					if i != j && clean[i][j] <= 0 {
						clean[i][j] = 1e9
					}
				}
			}
			if ok {
				dur = clean
			}
		} else if err != nil {
			tableErr = err
		}
	} else {
		tripErr = errors.New("маршрутизатор не настроен")
	}

	if baseSeq == nil {
		if dur != nil {
			sub := make([][]float64, m+1)
			for i := 0; i <= m; i++ {
				sub[i] = append([]float64{}, dur[i][:m+1]...)
			}
			tour := solvePathTSP(sub)
			baseSeq = make([]int, 0, m)
			for _, ni := range tour {
				if ni > 0 {
					baseSeq = append(baseSeq, ni-1)
				}
			}
			if len(baseSeq) != m {
				baseSeq = baseSeq[:0]
				for i := 0; i < m; i++ {
					baseSeq = append(baseSeq, i)
				}
			}
		} else {
			baseSeq = make([]int, 0, m)
			for i := 0; i < m; i++ {
				baseSeq = append(baseSeq, i)
			}
			if tripErr != nil {
				routeNote = "Порядок без оптимизации: " + tripErr.Error()
			}
			if tableErr != nil {
				routeNote += "; матрица недоступна: " + tableErr.Error()
			}
		}
	}

	// 7. Приоритет организаций и локальный поиск порядка.
	evalStops := make([]stopEval, m)
	for si, st := range selected {
		ev := stopEval{}
		for _, ei := range st.entries {
			if entries[ei].order.IsOrg {
				ev.org = true
			}
		}
		evalStops[si] = ev
	}
	finalSeq := baseSeq
	if dur != nil {
		finalSeq = optimizeOrder(baseSeq, dur, evalStops)
	}

	finalNodes := make([]int, 0, m+2)
	finalNodes = append(finalNodes, 0)
	for _, si := range finalSeq {
		finalNodes = append(finalNodes, si+1)
	}
	finalNodes = append(finalNodes, endNode)

	sameAsTrip := tripOK && intSlicesEqual(finalNodes, trip.Order)
	if sameAsTrip && len(legs) == m+1 {
		// OSRM /trip уже дал плечи и геометрию для этого порядка.
	} else {
		legs = nil
		geometry = nil
		var buildErr error
		if p.Router != nil {
			ordered := make([]Point, len(finalNodes))
			for i, ni := range finalNodes {
				ordered[i] = points[ni]
			}
			rt, err := p.Router.BuildRoute(ctx, ordered)
			if err == nil && rt != nil && len(rt.Legs) == m+1 {
				legs = rt.Legs
				geometry = rt.Geometry
			} else {
				buildErr = err
			}
		}
		if len(legs) == 0 {
			legs = make([]Leg, m+1)
			if dur != nil {
				for i := 0; i+1 < len(finalNodes); i++ {
					from, to := finalNodes[i], finalNodes[i+1]
					legs[i] = Leg{Duration: dur[from][to]}
				}
			}
			if buildErr != nil {
				if routeNote != "" {
					routeNote += " "
				}
				routeNote += "Маршрут по дорогам недоступен: " + buildErr.Error()
			}
		}
	}

	var totalTime, totalDist float64
	for _, l := range legs {
		totalTime += l.Duration
		totalDist += l.Distance
	}

	// 8. Строки в порядке объезда и ETA.
	rows := make([]PlanRow, 0, m+len(clarifyRows))
	t := float64(startSec)
	for pos, si := range finalSeq {
		st := selected[si]
		leg := Leg{}
		if pos < len(legs) {
			leg = legs[pos]
		}
		t += leg.Duration
		arrival := t
		for j, ei := range st.entries {
			e := entries[ei]
			row := PlanRow{
				ID: e.order.ID, Number: e.number, Address: e.order.Address,
				Query: e.query, Qty: e.qty, Status: "ok",
				Lat: e.point.Lat, Lon: e.point.Lon, Label: e.point.Label,
				IsOrg: e.order.IsOrg,
				ETA:   formatHM(arrival),
			}
			if j == 0 {
				row.LegDuration = leg.Duration
				row.LegDistance = leg.Distance
			} else {
				row.SameVisit = true
			}
			rows = append(rows, row)
		}
		t = arrival + serviceSec
	}
	rows = append(rows, clarifyRows...)

	msg := ""
	if n := len(remaining); n > 0 {
		left := 0
		for _, o := range remaining {
			left += o.Qty
		}
		msg = fmt.Sprintf("Осталось: %d адресов, %d бутылей.", n, left)
	}
	msg = strings.TrimSpace(strings.Join([]string{msg, oversizedNote, clarifyMsg, routeNote}, " "))

	return PlanResult{
		OK: true, Start: startPt, End: endPt,
		Rows: rows, Remaining: remaining,
		TotalTime: totalTime, TotalDist: totalDist,
		Geometry: geometry, Message: msg,
	}
}

func (p *RoutePlanner) resolve(ctx context.Context, addr, city string) (*Point, string, error) {
	addr = strings.TrimSpace(addr)
	if addr == "" {
		return nil, "", ErrGeoNotFound
	}
	variants := queryVariants(addr)
	if !containsFoldString(variants, addr) {
		variants = append([]string{addr}, variants...)
	}
	firstQuery := withCity(variants[0], city)
	if p.Geo == nil {
		return nil, firstQuery, ErrGeoNotFound
	}
	var lastErr error
	for _, v := range variants {
		q := withCity(v, city)
		pt, err := p.Geo.Resolve(ctx, q, city)
		if err == nil && pt != nil {
			return pt, q, nil
		}
		if err != nil && !errors.Is(err, ErrGeoNotFound) && lastErr == nil {
			lastErr = err
		}
		if ctx.Err() != nil {
			return nil, q, ctx.Err()
		}
	}
	if lastErr != nil {
		return nil, firstQuery, lastErr
	}
	return nil, firstQuery, ErrGeoNotFound
}

func resolveErrText(err error) string {
	if err == nil {
		return "адрес не найден"
	}
	return err.Error()
}

func containsFoldString(ss []string, s string) bool {
	for _, v := range ss {
		if strings.EqualFold(v, s) {
			return true
		}
	}
	return false
}

func clusterEntries(entries []planEntry) []addressCluster {
	cs := make([]addressCluster, 0, len(entries))
	for i := range entries {
		addr := entries[i].order.Address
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
	return cs
}

func groupPlanStops(entries []planEntry, radius float64) []planStop {
	stops := make([]planStop, 0, len(entries))
	for i := range entries {
		if entries[i].status != "ok" || entries[i].point == nil {
			continue
		}
		pt := *entries[i].point
		merged := false
		for si := range stops {
			if metersBetween(stops[si].point, pt) <= radius {
				stops[si].entries = append(stops[si].entries, i)
				stops[si].qty += entries[i].qty
				merged = true
				break
			}
		}
		if !merged {
			stops = append(stops, planStop{point: pt, entries: []int{i}, qty: entries[i].qty})
		}
	}
	return stops
}

// ---------- TSP (Held-Karp <=15, иначе nearest neighbour + Or-opt) ----------

func solvePathTSP(d [][]float64) []int {
	n := len(d)
	if n <= 1 {
		return []int{0}
	}
	for _, row := range d {
		if len(row) != n {
			return []int{0}
		}
	}
	if n <= 15 {
		return heldKarpPath(d, 0)
	}
	return orOptPath(d, nearestNeighbourFrom(d, 0))
}

func heldKarpPath(d [][]float64, start int) []int {
	n := len(d)
	rest := make([]int, 0, n-1)
	for i := 0; i < n; i++ {
		if i != start {
			rest = append(rest, i)
		}
	}
	m := len(rest)
	full := 1<<m - 1
	inf := math.Inf(1)
	dp := make([][]float64, 1<<m)
	parent := make([][]int, 1<<m)
	for mask := range dp {
		dp[mask] = make([]float64, m)
		parent[mask] = make([]int, m)
		for j := range dp[mask] {
			dp[mask][j] = inf
		}
	}
	for j := 0; j < m; j++ {
		dp[1<<j][j] = d[start][rest[j]]
	}
	for mask := 1; mask <= full; mask++ {
		for j := 0; j < m; j++ {
			if mask&(1<<j) == 0 || math.IsInf(dp[mask][j], 1) {
				continue
			}
			for k := 0; k < m; k++ {
				if mask&(1<<k) != 0 {
					continue
				}
				nm := mask | 1<<k
				if c := dp[mask][j] + d[rest[j]][rest[k]]; c < dp[nm][k] {
					dp[nm][k] = c
					parent[nm][k] = j
				}
			}
		}
	}
	last, best := 0, inf
	for j := 0; j < m; j++ {
		if c := dp[full][j]; c < best {
			best = c
			last = j
		}
	}
	rev := make([]int, 0, m)
	mask := full
	j := last
	for mask != 0 {
		rev = append(rev, rest[j])
		pj := parent[mask][j]
		mask ^= 1 << j
		j = pj
	}
	out := make([]int, 0, n)
	out = append(out, start)
	for i := len(rev) - 1; i >= 0; i-- {
		out = append(out, rev[i])
	}
	return out
}

func nearestNeighbourFrom(d [][]float64, start int) []int {
	n := len(d)
	visited := make([]bool, n)
	tour := make([]int, 0, n)
	cur := start
	visited[cur] = true
	tour = append(tour, cur)
	for len(tour) < n {
		next := -1
		best := math.Inf(1)
		for j := 0; j < n; j++ {
			if !visited[j] && d[cur][j] < best {
				best = d[cur][j]
				next = j
			}
		}
		if next < 0 {
			// Недостижимые узлы: берём первый непосещённый, чтобы не зациклиться.
			for j := 0; j < n; j++ {
				if !visited[j] {
					next = j
					break
				}
			}
		}
		visited[next] = true
		tour = append(tour, next)
		cur = next
	}
	return tour
}

func orOptPath(d [][]float64, tour []int) []int {
	n := len(tour)
	if n <= 2 {
		return tour
	}
	out := append([]int{}, tour...)
	for iter := 0; iter < 500; iter++ {
		best := pathCost(d, out)
		improved := false
		for l := 1; l <= 3 && !improved; l++ {
			for i := 1; i+l <= n && !improved; i++ {
				seg := append([]int{}, out[i:i+l]...)
				rest := make([]int, 0, n-l)
				rest = append(rest, out[:i]...)
				rest = append(rest, out[i+l:]...)
				for p := 1; p <= len(rest); p++ {
					if p == i {
						continue
					}
					cand := make([]int, 0, n)
					cand = append(cand, rest[:p]...)
					cand = append(cand, seg...)
					cand = append(cand, rest[p:]...)
					if c := pathCost(d, cand); c < best-1e-9 {
						out = cand
						improved = true
						break
					}
				}
			}
		}
		if !improved {
			return out
		}
	}
	return out
}

func pathCost(d [][]float64, tour []int) float64 {
	sum := 0.0
	for i := 0; i+1 < len(tour); i++ {
		if tour[i] >= 0 && tour[i] < len(d) && tour[i+1] >= 0 && tour[i+1] < len(d) {
			sum += d[tour[i]][tour[i+1]]
		}
	}
	return sum
}

// ---------- порядок с приоритетом организаций ----------

// evalOrder оценивает последовательность остановов: время в пути + штрафы
// за нарушение приоритета организаций.
func evalOrder(seq []int, dur [][]float64, sw []stopEval) float64 {
	m := len(sw)
	if len(seq) == 0 {
		if m+1 < len(dur) && 0 < len(dur[0]) {
			return dur[0][m+1]
		}
		return 0
	}
	prev := 0
	cost := 0.0
	nonOrg := 0
	for _, si := range seq {
		node := si + 1
		if prev < len(dur) && node < len(dur[prev]) {
			cost += dur[prev][node]
		}
		w := sw[si]
		if w.org && nonOrg > 0 {
			cost += float64(nonOrg) * orgOrderPenalty
		}
		if !w.org {
			nonOrg++
		}
		prev = node
	}
	endNode := m + 1
	if prev < len(dur) && endNode < len(dur[prev]) {
		cost += dur[prev][endNode]
	}
	return cost
}

// optimizeOrder улучшает базовый порядок локальным поиском (2-opt + Or-opt)
// с минимизацией времени в пути и штрафа за нарушение приоритета организаций.
func optimizeOrder(seq []int, dur [][]float64, sw []stopEval) []int {
	n := len(seq)
	if n <= 1 {
		return append([]int{}, seq...)
	}
	out := append([]int{}, seq...)
	best := evalOrder(out, dur, sw)
	for iter := 0; iter < 200; iter++ {
		improved := false
		// 2-opt: разворот отрезка.
		for i := 0; i < n-1 && !improved; i++ {
			for j := i + 1; j < n; j++ {
				cand := append([]int{}, out...)
				for l, r := i, j; l < r; l, r = l+1, r-1 {
					cand[l], cand[r] = cand[r], cand[l]
				}
				if c := evalOrder(cand, dur, sw); c < best-1e-9 {
					out, best, improved = cand, c, true
					break
				}
			}
		}
		if improved {
			continue
		}
		// Or-opt: перенос отрезка длиной 1..3 в другое место.
		for l := 1; l <= 3 && l < n && !improved; l++ {
			for i := 0; i+l <= n && !improved; i++ {
				seg := append([]int{}, out[i:i+l]...)
				rest := make([]int, 0, n-l)
				rest = append(rest, out[:i]...)
				rest = append(rest, out[i+l:]...)
				for pos := 0; pos <= len(rest); pos++ {
					if pos == i {
						continue
					}
					cand := make([]int, 0, n)
					cand = append(cand, rest[:pos]...)
					cand = append(cand, seg...)
					cand = append(cand, rest[pos:]...)
					if c := evalOrder(cand, dur, sw); c < best-1e-9 {
						out, best, improved = cand, c, true
						break
					}
				}
			}
		}
		if !improved {
			break
		}
	}
	return out
}

// ---------- время ----------

// parseHM разбирает «HH:MM» (или «H») в секунды от начала суток.
func parseHM(s string) (int, bool) {
	s = strings.TrimSpace(s)
	if s == "" {
		return 0, false
	}
	parts := strings.SplitN(s, ":", 2)
	h, err := strconv.Atoi(strings.TrimSpace(parts[0]))
	if err != nil || h < 0 || h > 24 {
		return 0, false
	}
	m := 0
	if len(parts) == 2 {
		m, err = strconv.Atoi(strings.TrimSpace(parts[1]))
		if err != nil || m < 0 || m > 59 {
			return 0, false
		}
	}
	if h == 24 && m != 0 {
		return 0, false
	}
	return h*3600 + m*60, true
}

func formatHM(sec float64) string {
	if sec < 0 {
		sec = 0
	}
	total := int(math.Round(sec / 60))
	h := total / 60
	m := total % 60
	return fmt.Sprintf("%02d:%02d", h, m)
}

func intSlicesEqual(a, b []int) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func clampRadius(v float64) float64 {
	if v < 0 {
		return 0
	}
	if v > 1000 {
		return 1000
	}
	return v
}

func (s *Service) routePlan(snap json.RawMessage, db *sql.DB, body string) string {
	if len(snap) == 0 {
		return errJSON("нет данных для маршрута — сначала синхронизируйтесь")
	}
	var root map[string]any
	if err := json.Unmarshal(snap, &root); err != nil {
		return errJSON("некорректный снимок")
	}
	if me, ok := root["me"].(map[string]any); ok {
		if rolesAny, ok := me["roles"].([]any); ok {
			allowed := false
			for _, r := range rolesAny {
				if rs, _ := r.(string); rs == "admin" || rs == "dispatcher" {
					allowed = true
				}
			}
			if !allowed {
				return errJSON("нет доступа")
			}
		}
	}
	var req PlanRequest
	if err := json.Unmarshal([]byte(body), &req); err != nil {
		return errJSON("некорректный json запроса")
	}
	req.Date = strings.TrimSpace(req.Date)
	req.CourierID = strings.TrimSpace(req.CourierID)
	req.Start = strings.TrimSpace(req.Start)
	req.End = strings.TrimSpace(req.End)
	req.City = strings.TrimSpace(req.City)

	loaded := loadPlanOrdersFromSnapshot(root, &req)
	hasSource := len(req.Remaining) > 0 || len(req.OrderIDs) > 0 || req.Date != ""
	if !hasSource {
		return errJSON("укажи дату")
	}
	if len(loaded) == 0 && len(req.Remaining) == 0 {
		msg := "Список адресов пуст"
		if req.Date != "" {
			msg = "Нет заказов на " + req.Date
		}
		b, _ := json.Marshal(PlanResult{OK: true, Rows: []PlanRow{}, Remaining: []PlanOrder{}, Geometry: []LatLng{}, Message: msg})
		return string(b)
	}

	settings, _ := root["settings"].(map[string]any)
	setting := func(key string) string {
		if settings == nil {
			return ""
		}
		if v, ok := settings[key].(string); ok {
			return strings.TrimSpace(v)
		}
		return ""
	}
	city := setting("city")
	serviceMin := defaultServiceMin
	if n, err := strconv.Atoi(setting("service_min")); err == nil && n >= 0 && n <= 240 {
		serviceMin = n
	}
	groupRadius := defaultRadius
	if f, err := strconv.ParseFloat(setting("group_radius"), 64); err == nil {
		groupRadius = clampRadius(f)
	}
	geoKey := setting("geoapify_key")

	planner := &RoutePlanner{
		Geo:         NewGeoClient(db, geoKey),
		Router:      NewOSRMClient(),
		ServiceMin:  serviceMin,
		GroupRadius: groupRadius,
	}
	orders := loaded
	if len(req.Remaining) > 0 {
		orders = req.Remaining
	}
	if req.City == "" {
		req.City = city
	}
	gr := groupRadius
	if req.GroupRadius != nil {
		gr = clampRadius(float64(*req.GroupRadius))
	}
	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)
	defer cancel()
	res := planner.Plan(ctx, PlanInput{
		Orders:      orders,
		Start:       req.Start,
		End:         req.End,
		Load:        req.Load,
		City:        req.City,
		StartTime:   req.StartTime,
		GroupRadius: &gr,
	})
	b, err := json.Marshal(res)
	if err != nil {
		return errJSON(err.Error())
	}
	return string(b)
}

func loadPlanOrdersFromSnapshot(root map[string]any, req *PlanRequest) []PlanOrder {
	ordersAny, _ := root["orders"].([]any)
	addressesAny, _ := root["addresses"].([]any)
	addrByID := map[string]map[string]any{}
	for _, a := range addressesAny {
		if am, ok := a.(map[string]any); ok {
			if id, _ := am["id"].(string); id != "" {
				addrByID[id] = am
			}
		}
	}
	type selectedOrder struct {
		o         map[string]any
		createdAt float64
	}
	var selected []selectedOrder
	for _, oa := range ordersAny {
		o, ok := oa.(map[string]any)
		if !ok {
			continue
		}
		if deleted, _ := o["deleted"].(bool); deleted {
			continue
		}
		status, _ := o["status"].(string)
		if status == "cancelled" || status == "canceled" {
			continue
		}
		if len(req.OrderIDs) > 0 {
			id, _ := o["id"].(string)
			found := false
			for _, x := range req.OrderIDs {
				if x == id {
					found = true
					break
				}
			}
			if !found {
				continue
			}
		} else {
			date, _ := o["deliveryDate"].(string)
			if date != strings.TrimSpace(req.Date) {
				continue
			}
			if status != "new" && status != "assigned" {
				continue
			}
			courier := strings.TrimSpace(req.CourierID)
			if courier != "" {
				oc, _ := o["courierId"].(string)
				if oc != "" && oc != courier {
					continue
				}
			}
		}
		created, _ := o["createdAt"].(float64)
		selected = append(selected, selectedOrder{o: o, createdAt: created})
	}
	sort.SliceStable(selected, func(i, j int) bool { return selected[i].createdAt < selected[j].createdAt })
	out := make([]PlanOrder, 0, len(selected))
	for i, so := range selected {
		o := so.o
		address, _ := o["addressText"].(string)
		address = strings.TrimSpace(address)
		addressID, _ := o["addressId"].(string)
		addr := addrByID[addressID]
		if address == "" && addr != nil {
			address, _ = addr["canonical"].(string)
			address = strings.TrimSpace(address)
		}
		isOrg, _ := o["isOrg"].(bool)
		if !isOrg && addr != nil {
			isOrg, _ = addr["isOrg"].(bool)
		}
		bottles, _ := o["bottles"].(float64)
		id, _ := o["id"].(string)
		out = append(out, PlanOrder{
			ID:      id,
			Address: address,
			Qty:     int(bottles),
			Number:  strconv.Itoa(i + 1),
			IsOrg:   isOrg,
		})
	}
	return out
}
