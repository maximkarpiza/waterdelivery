package tsp

import "math"

// Solve returns the visit cycle for the duration matrix.
// durations[i][j] is the travel time from node i to node j (seconds); the
// matrix may be asymmetric. Node 0 is the fixed start and finish; the result
// starts with 0 and lists every node exactly once, without repeating 0 at the
// end: [0 j1 j2 ... jk] means 0 -> j1 -> ... -> jk -> 0.
func Solve(durations [][]float64) []int {
	n := len(durations)
	if n <= 1 {
		return []int{0}
	}
	for _, row := range durations {
		if len(row) != n {
			return []int{0}
		}
	}
	if n <= 15 {
		return heldKarp(durations)
	}
	return orOpt(durations, nearestNeighbour(durations))
}

func heldKarp(d [][]float64) []int {
	n := len(d)
	m := n - 1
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
		dp[1<<j][j] = d[0][j+1]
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
				if c := dp[mask][j] + d[j+1][k+1]; c < dp[nm][k] {
					dp[nm][k] = c
					parent[nm][k] = j
				}
			}
		}
	}

	last := 0
	best := inf
	for j := 0; j < m; j++ {
		if c := dp[full][j] + d[j+1][0]; c < best {
			best = c
			last = j
		}
	}

	order := make([]int, 0, m)
	mask := full
	j := last
	for mask != 0 {
		order = append(order, j+1)
		pj := parent[mask][j]
		mask ^= 1 << j
		j = pj
	}
	// order currently runs backwards; reverse it and prepend the start.
	tour := make([]int, 0, n)
	tour = append(tour, 0)
	for i := len(order) - 1; i >= 0; i-- {
		tour = append(tour, order[i])
	}
	return tour
}

// SolvePath returns an open visit order: it starts at start, visits every node
// once and does not return. The matrix may be asymmetric.
func SolvePath(durations [][]float64, start int) []int {
	n := len(durations)
	if n <= 1 {
		return []int{0}
	}
	for _, row := range durations {
		if len(row) != n {
			return []int{0}
		}
	}
	if start < 0 || start >= n {
		start = 0
	}
	if n <= 15 {
		return heldKarpPath(durations, start)
	}
	return orOptPath(durations, nearestNeighbourFrom(durations, start))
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

func nearestNeighbour(d [][]float64) []int {
	return nearestNeighbourFrom(d, 0)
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
		visited[next] = true
		tour = append(tour, next)
		cur = next
	}
	return tour
}

func orOptPath(d [][]float64, tour []int) []int {
	n := len(tour)
	for {
		best := pathCost(d, tour)
		improved := false
		for l := 1; l <= 3 && !improved; l++ {
			for i := 1; i+l <= n && !improved; i++ {
				seg := tour[i : i+l]
				rest := make([]int, 0, n-l)
				rest = append(rest, tour[:i]...)
				rest = append(rest, tour[i+l:]...)
				for p := 1; p <= len(rest); p++ {
					cand := make([]int, 0, n)
					cand = append(cand, rest[:p]...)
					cand = append(cand, seg...)
					cand = append(cand, rest[p:]...)
					if c := pathCost(d, cand); c < best-1e-9 {
						tour = cand
						improved = true
						break
					}
				}
			}
		}
		if !improved {
			return tour
		}
	}
}

func pathCost(d [][]float64, tour []int) float64 {
	sum := 0.0
	for i := 0; i+1 < len(tour); i++ {
		sum += d[tour[i]][tour[i+1]]
	}
	return sum
}

func orOpt(d [][]float64, tour []int) []int {
	n := len(tour)
	for {
		best := tourCost(d, tour)
		improved := false
		for l := 1; l <= 2 && !improved; l++ {
			for i := 1; i+l <= n && !improved; i++ {
				seg := tour[i : i+l]
				rest := make([]int, 0, n-l)
				rest = append(rest, tour[:i]...)
				rest = append(rest, tour[i+l:]...)
				for p := 1; p <= len(rest); p++ {
					cand := make([]int, 0, n)
					cand = append(cand, rest[:p]...)
					cand = append(cand, seg...)
					cand = append(cand, rest[p:]...)
					if c := tourCost(d, cand); c < best-1e-9 {
						tour = cand
						improved = true
						break
					}
				}
			}
		}
		if !improved {
			return tour
		}
	}
}

func tourCost(d [][]float64, tour []int) float64 {
	sum := 0.0
	for i := range tour {
		from := tour[i]
		to := tour[(i+1)%len(tour)]
		sum += d[from][to]
	}
	return sum
}
