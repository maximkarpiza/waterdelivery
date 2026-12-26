package tsp

import (
	"math"
	"math/rand"
	"testing"
)

func costOf(d [][]float64, tour []int) float64 {
	sum := 0.0
	for i := range tour {
		sum += d[tour[i]][tour[(i+1)%len(tour)]]
	}
	return sum
}

func checkCycle(t *testing.T, tour []int, n int) {
	t.Helper()
	if len(tour) != n {
		t.Fatalf("length = %d, want %d", len(tour), n)
	}
	if tour[0] != 0 {
		t.Fatalf("first = %d, want 0", tour[0])
	}
	seen := make([]bool, n)
	for _, v := range tour {
		if v < 0 || v >= n || seen[v] {
			t.Fatalf("bad node %d in %v", v, tour)
		}
		seen[v] = true
	}
}

func TestSymmetricSquare(t *testing.T) {
	// Unit square: optimal cycle costs 4.
	s := math.Sqrt2
	d := [][]float64{
		{0, 1, s, 1},
		{1, 0, 1, s},
		{s, 1, 0, 1},
		{1, s, 1, 0},
	}
	tour := Solve(d)
	checkCycle(t, tour, 4)
	if c := costOf(d, tour); math.Abs(c-4) > 1e-9 {
		t.Fatalf("cost = %v, want 4 (tour %v)", c, tour)
	}
}

func TestAsymmetricBruteForce(t *testing.T) {
	d := [][]float64{
		{0, 7, 2, 9, 4, 6},
		{3, 0, 8, 1, 5, 2},
		{9, 4, 0, 6, 7, 3},
		{2, 6, 5, 0, 8, 1},
		{4, 3, 9, 2, 0, 7},
		{5, 8, 1, 4, 6, 0},
	}
	n := len(d)
	bestCost := math.Inf(1)
	order := []int{1, 2, 3, 4, 5}
	var bestOrder []int
	var permute func(int)
	permute = func(k int) {
		if k == len(order) {
			tour := append([]int{0}, order...)
			if c := costOf(d, tour); c < bestCost {
				bestCost = c
				bestOrder = append([]int(nil), tour...)
			}
			return
		}
		for i := k; i < len(order); i++ {
			order[k], order[i] = order[i], order[k]
			permute(k + 1)
			order[k], order[i] = order[i], order[k]
		}
	}
	permute(0)

	tour := Solve(d)
	checkCycle(t, tour, n)
	if c := costOf(d, tour); math.Abs(c-bestCost) > 1e-9 {
		t.Fatalf("cost = %v, want %v (got %v, best %v)", c, bestCost, tour, bestOrder)
	}
}

func TestLargeDeterministic(t *testing.T) {
	const n = 20
	rng := rand.New(rand.NewSource(42))
	d := make([][]float64, n)
	for i := range d {
		d[i] = make([]float64, n)
		for j := range d[i] {
			if i != j {
				d[i][j] = float64(rng.Intn(1000) + 1)
			}
		}
	}
	tour := Solve(d)
	checkCycle(t, tour, n)
}

func TestTrivial(t *testing.T) {
	if got := Solve(nil); len(got) != 1 || got[0] != 0 {
		t.Fatalf("n=0: %v", got)
	}
	if got := Solve([][]float64{{0}}); len(got) != 1 || got[0] != 0 {
		t.Fatalf("n=1: %v", got)
	}
	two := [][]float64{{0, 5}, {3, 0}}
	got := Solve(two)
	checkCycle(t, got, 2)
}

func pathCostOf(d [][]float64, tour []int) float64 {
	sum := 0.0
	for i := 0; i+1 < len(tour); i++ {
		sum += d[tour[i]][tour[i+1]]
	}
	return sum
}

func TestSolvePathBruteForce(t *testing.T) {
	d := [][]float64{
		{0, 7, 2, 9, 4, 6},
		{3, 0, 8, 1, 5, 2},
		{9, 4, 0, 6, 7, 3},
		{2, 6, 5, 0, 8, 1},
		{4, 3, 9, 2, 0, 7},
		{5, 8, 1, 4, 6, 0},
	}
	const start = 2
	n := len(d)
	rest := []int{0, 1, 3, 4, 5}
	best := math.Inf(1)
	var bestOrder []int
	order := append([]int(nil), rest...)
	var permute func(int)
	permute = func(k int) {
		if k == len(order) {
			tour := append([]int{start}, order...)
			if c := pathCostOf(d, tour); c < best {
				best = c
				bestOrder = append([]int(nil), tour...)
			}
			return
		}
		for i := k; i < len(order); i++ {
			order[k], order[i] = order[i], order[k]
			permute(k + 1)
			order[k], order[i] = order[i], order[k]
		}
	}
	permute(0)

	tour := SolvePath(d, start)
	if len(tour) != n || tour[0] != start {
		t.Fatalf("tour = %v, want length %d starting at %d", tour, n, start)
	}
	seen := make([]bool, n)
	for _, v := range tour {
		if seen[v] {
			t.Fatalf("duplicate node %d in %v", v, tour)
		}
		seen[v] = true
	}
	if c := pathCostOf(d, tour); math.Abs(c-best) > 1e-9 {
		t.Fatalf("cost = %v, want %v (got %v, best %v)", c, best, tour, bestOrder)
	}
}

func TestSolvePathLarge(t *testing.T) {
	const n = 22
	rng := rand.New(rand.NewSource(7))
	d := make([][]float64, n)
	for i := range d {
		d[i] = make([]float64, n)
		for j := range d[i] {
			if i != j {
				d[i][j] = float64(rng.Intn(1000) + 1)
			}
		}
	}
	tour := SolvePath(d, 0)
	if len(tour) != n || tour[0] != 0 {
		t.Fatalf("bad tour %v", tour)
	}
	// An open path must not be worse than the closed cycle on the same matrix.
	if pathCostOf(d, tour) >= costOf(d, Solve(d)) {
		t.Fatalf("path cost %.1f not better than cycle %.1f", pathCostOf(d, tour), costOf(d, Solve(d)))
	}
}
