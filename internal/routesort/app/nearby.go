package app

// nearbySameNameMeters is how close stops on the same street or named place
// must be to be treated as one group on the route.
const nearbySameNameMeters = 1000.0

// firstAddressToken returns the leading meaningful word of an address: the
// street or place name ("Вишневского", "Куйбышева", ...).
func firstAddressToken(addr string) string {
	toks := addressTokens(addr)
	if len(toks) == 0 {
		return ""
	}
	return toks[0]
}

// namedStopGroups partitions stops into groups that share a street/place name
// and lie within limit metres of the group's first stop. Groups never chain
// along a long street: each next stop is checked against the anchor only.
func namedStopGroups(stops []stop, entries []entry, limit float64) [][]int {
	n := len(stops)
	keys := make([]string, n)
	for i := range stops {
		if len(stops[i].entries) > 0 {
			keys[i] = firstAddressToken(entries[stops[i].entries[0]].row.Address)
		}
	}
	assigned := make([]bool, n)
	groups := make([][]int, 0, n)
	for i := 0; i < n; i++ {
		if assigned[i] {
			continue
		}
		assigned[i] = true
		g := []int{i}
		if keys[i] != "" {
			for j := i + 1; j < n; j++ {
				if assigned[j] || keys[j] == "" || !tokensMatch(keys[i], keys[j]) {
					continue
				}
				if metersBetween(stops[i].point, stops[j].point) <= limit {
					assigned[j] = true
					g = append(g, j)
				}
			}
		}
		groups = append(groups, g)
	}
	return groups
}

// keepNamedGroupsTogether makes every multi-stop group consecutive in the
// visit sequence. Members of a group keep their relative order, and the group
// is placed where its first member appeared.
func keepNamedGroupsTogether(seq []int, groupOf [][]int) []int {
	maxStop := -1
	for _, g := range groupOf {
		for _, si := range g {
			if si > maxStop {
				maxStop = si
			}
		}
	}
	if maxStop < 0 {
		return seq
	}
	gid := make([]int, maxStop+1)
	for i := range gid {
		gid[i] = -1
	}
	multi := 0
	for gi, g := range groupOf {
		if len(g) < 2 {
			continue
		}
		for _, si := range g {
			if si >= 0 && si < len(gid) {
				gid[si] = gi
			}
		}
		multi++
	}
	if multi == 0 {
		return seq
	}
	placed := make(map[int]bool, multi)
	out := make([]int, 0, len(seq))
	for _, si := range seq {
		if si < 0 || si >= len(gid) || gid[si] < 0 {
			out = append(out, si)
			continue
		}
		gi := gid[si]
		if placed[gi] {
			continue
		}
		placed[gi] = true
		for _, other := range seq {
			if other >= 0 && other < len(gid) && gid[other] == gi {
				out = append(out, other)
			}
		}
	}
	return out
}

func sameStopSeq(a, b []int) bool {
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
