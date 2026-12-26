package app

import (
	"context"
	"fmt"
	"math"
	"sort"
	"strings"

	"waterdelivery/desktop/internal/routesort/models"
	"waterdelivery/desktop/internal/routesort/osrm"
)

// hasOrderPositions reports whether at least one order carries an explicit
// route position from the pasted list.
func hasOrderPositions(entries []entry) bool {
	for i := range entries {
		if entries[i].row.Position > 0 {
			return true
		}
	}
	return false
}

type orderedStop struct {
	st       stop
	src      []entry
	position int
}

// planPositionedRun keeps the order defined by pasted positions and inserts
// new addresses (without a position) into the cheapest gaps.
func (s *Service) planPositionedRun(ctx context.Context, req models.PlanRequest, entries []entry, clarifyRows []models.SortRow, clarifyMsg, city string, radius int) models.PlanResult {
	posEntries := make([]entry, 0, len(entries))
	newEntries := make([]entry, 0, len(entries))
	for _, e := range entries {
		if e.status == "clarify" {
			continue
		}
		if e.row.Position > 0 {
			posEntries = append(posEntries, e)
		} else {
			newEntries = append(newEntries, e)
		}
	}
	sort.SliceStable(posEntries, func(i, j int) bool {
		return posEntries[i].row.Position < posEntries[j].row.Position
	})
	posStops := groupStops(posEntries, float64(radius))
	newStops := groupStops(newEntries, float64(radius))
	if len(posStops) == 0 && len(newStops) == 0 {
		if len(clarifyRows) > 0 {
			return models.PlanResult{Rows: clarifyRows, Message: strings.TrimSpace(clarifyMsg)}
		}
		return models.PlanResult{Message: "Список адресов пуст"}
	}

	startRes, endRes, fail := s.resolveRunEnds(ctx, req, city, clarifyRows, clarifyMsg)
	if fail != nil {
		return *fail
	}
	start := *startRes.point
	end := *endRes.point
	capacity := req.Load

	// Positioned stops go into this run as a prefix of the old route so the
	// next run gets the rest and the old sequence never shuffles.
	used := 0
	oversized := make([]string, 0)
	baseIdx := make([]int, 0, len(posStops))
	baseIncluded := make([]bool, len(posStops))
	for i := range posStops {
		q := stopQty(posStops[i], posEntries)
		if q > capacity {
			oversized = append(oversized, fmt.Sprintf("%s (%d бут.)", stopDisplayLabel(posStops[i], posEntries), q))
			continue
		}
		if used+q > capacity {
			break
		}
		used += q
		baseIdx = append(baseIdx, i)
		baseIncluded[i] = true
	}

	// New addresses are not tied to a position: when there is not enough room
	// for all, take the ones farther from the loading point first and leave
	// the nearby addresses for the next loading.
	type newCand struct {
		idx  int
		qty  int
		cost float64
	}
	cands := make([]newCand, 0, len(newStops))
	for i := range newStops {
		q := stopQty(newStops[i], newEntries)
		if q > capacity {
			oversized = append(oversized, fmt.Sprintf("%s (%d бут.)", stopDisplayLabel(newStops[i], newEntries), q))
			continue
		}
		cost := metersBetween(start, newStops[i].point)
		cands = append(cands, newCand{idx: i, qty: q, cost: cost})
	}
	sort.SliceStable(cands, func(i, j int) bool { return cands[i].cost > cands[j].cost })
	newIdx := make([]int, 0, len(newStops))
	newIncluded := make([]bool, len(newStops))
	for _, c := range cands {
		if used+c.qty > capacity {
			continue
		}
		used += c.qty
		newIdx = append(newIdx, c.idx)
		newIncluded[c.idx] = true
	}

	oversizedNote := ""
	if len(oversized) > 0 {
		oversizedNote = " Больше загрузки: " + strings.Join(oversized, ", ") + "."
	}

	remaining := make([]models.PlanOrder, 0)
	appendStop := func(st stop, src []entry) {
		for _, ei := range st.entries {
			e := src[ei]
			remaining = append(remaining, models.PlanOrder{
				Address:  e.row.Address,
				Qty:      e.row.Qty,
				Number:   e.number,
				Index:    e.row.Index,
				Extra:    e.extra,
				Position: e.row.Position,
			})
		}
	}
	for i := range posStops {
		if !baseIncluded[i] {
			appendStop(posStops[i], posEntries)
		}
	}
	for i := range newStops {
		if !newIncluded[i] {
			appendStop(newStops[i], newEntries)
		}
	}

	if len(baseIdx) == 0 && len(newIdx) == 0 {
		return models.PlanResult{
			Start:     startRes.point,
			End:       endRes.point,
			Remaining: remaining,
			Message:   fmt.Sprintf("В рейс на %d бутылей не влезло ни одного адреса", capacity) + oversizedNote,
		}
	}

	baseOrd := make([]orderedStop, 0, len(baseIdx))
	basePos := make([]int, 0, len(baseIdx))
	for _, i := range baseIdx {
		st := posStops[i]
		pos := 0
		if len(st.entries) > 0 {
			pos = posEntries[st.entries[0]].row.Position
		}
		baseOrd = append(baseOrd, orderedStop{st: st, src: posEntries, position: pos})
		basePos = append(basePos, pos)
	}
	newOrd := make([]orderedStop, 0, len(newIdx))
	for _, i := range newIdx {
		newOrd = append(newOrd, orderedStop{st: newStops[i], src: newEntries})
	}

	mat := s.positionedCostMatrix(ctx, start, end, baseOrd, newOrd)
	seq := orderWithInsertions(basePos, len(newOrd), mat)
	finalStops := make([]orderedStop, 0, len(seq))
	for _, item := range seq {
		if item < len(baseOrd) {
			finalStops = append(finalStops, baseOrd[item])
		} else {
			finalStops = append(finalStops, newOrd[item-len(baseOrd)])
		}
	}

	points := make([]models.Point, 0, len(finalStops)+2)
	points = append(points, start)
	for _, st := range finalStops {
		points = append(points, st.st.point)
	}
	points = append(points, end)
	emitProgress(models.Progress{Stage: "route", Message: "Маршрут рейса"})
	route, routeErr := s.osrm.BuildRoute(ctx, points)
	var legs []osrm.Leg
	result := models.PlanResult{Start: startRes.point, End: endRes.point, Remaining: remaining}
	if routeErr == nil {
		legs = route.Legs
		result.Geometry = route.Geometry
	}
	for si, st := range finalStops {
		var legDur, legDist float64
		if routeErr == nil && si < len(legs) {
			legDur = legs[si].Duration
			legDist = legs[si].Distance
		}
		for j, ei := range st.st.entries {
			e := st.src[ei]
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
	for _, leg := range legs {
		result.TotalTime += leg.Duration
		result.TotalDist += leg.Distance
	}
	result.Rows = append(result.Rows, clarifyRows...)

	inserted := 0
	for i := range newStops {
		if newIncluded[i] {
			inserted += len(newStops[i].entries)
		}
	}
	msg := ""
	if len(result.Remaining) > 0 {
		left := 0
		for _, o := range result.Remaining {
			left += o.Qty
		}
		msg += fmt.Sprintf(" Осталось: %d адресов, %d бутылей.", len(result.Remaining), left)
	}
	if inserted > 0 {
		msg += fmt.Sprintf(" Встроено новых адресов: %d.", inserted)
	}
	if oversizedNote != "" {
		msg += oversizedNote
	}
	if clarifyMsg != "" {
		msg += clarifyMsg
	}
	if routeErr != nil {
		msg += " Маршрут по дорогам недоступен: " + routeErr.Error()
	}
	result.Message = strings.TrimSpace(msg)
	return result
}

func stopDisplayLabel(st stop, entries []entry) string {
	label := st.point.Label
	if label == "" && len(st.entries) > 0 {
		label = entries[st.entries[0]].row.Address
	}
	return label
}

// positionedCostMatrix returns a square travel-cost matrix for the node order
// [start, base stops..., end, added stops...]. OSRM durations are preferred;
// straight-line distances are the fallback when the table is unavailable.
func (s *Service) positionedCostMatrix(ctx context.Context, start, end models.Point, base, added []orderedStop) [][]float64 {
	pts := make([]models.Point, 0, len(base)+len(added)+2)
	pts = append(pts, start)
	for _, st := range base {
		pts = append(pts, st.st.point)
	}
	pts = append(pts, end)
	for _, st := range added {
		pts = append(pts, st.st.point)
	}
	n := len(pts)
	mat := make([][]float64, n)
	for i := range mat {
		mat[i] = make([]float64, n)
	}
	if d, err := s.osrm.TableDurations(ctx, pts); err == nil && len(d) == n {
		ok := true
		for i := range d {
			if len(d[i]) != n {
				ok = false
				break
			}
		}
		if ok {
			for i := 0; i < n; i++ {
				for j := 0; j < n; j++ {
					if i == j {
						continue
					}
					v := d[i][j]
					if v < 0 || math.IsInf(v, 0) || math.IsNaN(v) {
						v = 1e12
					}
					mat[i][j] = v
				}
			}
			return mat
		}
	}
	for i := 0; i < n; i++ {
		for j := 0; j < n; j++ {
			if i != j {
				mat[i][j] = metersBetween(pts[i], pts[j])
			}
		}
	}
	return mat
}

// orderWithInsertions keeps the base order and inserts every added stop into
// the cheapest gap. basePos is the route position of each base stop: equal
// neighbouring positions are one visit and are never split by an insertion.
// cost is the matrix for nodes [start, base..., end, added...].
func orderWithInsertions(basePos []int, addedCount int, cost [][]float64) []int {
	baseCount := len(basePos)
	endNode := baseCount + 1
	seq := make([]int, 0, baseCount+addedCount+2)
	seq = append(seq, 0)
	for i := 0; i < baseCount; i++ {
		seq = append(seq, i+1)
	}
	seq = append(seq, endNode)
	remaining := make([]bool, addedCount)
	for i := range remaining {
		remaining[i] = true
	}
	for left := addedCount; left > 0; left-- {
		bestAdded, bestGap := -1, -1
		bestCost := math.Inf(1)
		for ai := 0; ai < addedCount; ai++ {
			if !remaining[ai] {
				continue
			}
			node := baseCount + 2 + ai
			for g := 0; g+1 < len(seq); g++ {
				a, b := seq[g], seq[g+1]
				if a >= 1 && a <= baseCount && b >= 1 && b <= baseCount &&
					basePos[a-1] == basePos[b-1] && basePos[a-1] > 0 {
					continue
				}
				delta := cost[a][node] + cost[node][b] - cost[a][b]
				if delta < bestCost-1e-9 {
					bestCost = delta
					bestAdded = ai
					bestGap = g
				}
			}
		}
		if bestAdded < 0 {
			break
		}
		node := baseCount + 2 + bestAdded
		seq = append(seq, 0)
		copy(seq[bestGap+2:], seq[bestGap+1:])
		seq[bestGap+1] = node
		remaining[bestAdded] = false
	}
	out := make([]int, 0, baseCount+addedCount)
	for _, node := range seq {
		if node == 0 || node == endNode {
			continue
		}
		if node <= baseCount {
			out = append(out, node-1)
		} else {
			out = append(out, baseCount+(node-(baseCount+2)))
		}
	}
	return out
}
