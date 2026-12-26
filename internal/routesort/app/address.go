package app

import (
	"regexp"
	"strings"
	"unicode"
)

var (
	addrTokenRe   = regexp.MustCompile(`[\p{L}\p{N}]+(?:[-/][\p{L}\p{N}]+)*`)
	parenRe       = regexp.MustCompile(`\([^)]*\)`)
	houseSuffixRe = regexp.MustCompile(`(\d+\p{L}?)-\d+`)
)

// addressNoise are words that describe the kind of object rather than the
// address itself; they are dropped before comparing or geocoding.
var addressNoise = map[string]bool{
	"улица": true, "ул": true, "проспект": true, "просп": true, "пр": true,
	"переулок": true, "пер": true, "бульвар": true, "бул": true, "площадь": true, "пл": true,
	"проезд": true, "шоссе": true, "ш": true, "набережная": true, "наб": true,
	"микрорайон": true, "мкр": true, "квартал": true, "район": true, "город": true, "г": true,
	"поселок": true, "пос": true, "село": true, "деревня": true, "станица": true,
	"корпус": true, "корп": true, "строение": true, "стр": true, "владение": true, "вл": true,
}

// officeWords mark a room, office or apartment number that is not part of the
// street address.
var officeWords = map[string]bool{
	"ап": true, "апп": true, "апартаменты": true, "квартира": true, "кв": true,
	"офис": true, "оф": true, "кабинет": true, "каб": true, "комната": true,
	"комн": true, "ком": true, "помещение": true, "пом": true, "павильон": true,
	"пав": true, "бутик": true, "секция": true, "секц": true, "этаж": true,
	"подъезд": true, "подьезд": true,
}

func normalizeAddr(s string) string {
	s = strings.ToLower(strings.TrimSpace(s))
	return strings.ReplaceAll(s, "ё", "е")
}

func isNumberToken(s string) bool {
	if s == "" {
		return false
	}
	for _, r := range s {
		if !unicode.IsDigit(r) {
			return false
		}
	}
	return true
}

func startsWithDigit(s string) bool {
	for _, r := range s {
		return unicode.IsDigit(r)
	}
	return false
}

func isWordToken(s string) bool {
	if s == "" {
		return false
	}
	for _, r := range s {
		if unicode.IsDigit(r) {
			return false
		}
	}
	return true
}

// cleanQuery drops office/apartment qualifiers from an address so the
// geocoder sees "Соловьяненко 115а" instead of "Соловьяненко 115а 405 Ап".
func cleanQuery(s string) string {
	s = parenRe.ReplaceAllString(s, " ")
	toks := addrTokenRe.FindAllString(s, -1)
	out := make([]string, 0, len(toks))
	for i := 0; i < len(toks); i++ {
		low := normalizeAddr(toks[i])
		next := ""
		if i+1 < len(toks) {
			next = normalizeAddr(toks[i+1])
		}
		// "405 Ап" and "кв 20"
		if officeWords[next] || (officeWords[low] && isNumberToken(next)) {
			i++
			continue
		}
		if officeWords[low] {
			continue
		}
		out = append(out, toks[i])
	}
	return strings.Join(out, " ")
}

// streetHouse returns the rightmost "street house" pair in the address.
func streetHouse(s string) string {
	toks := addrTokenRe.FindAllString(normalizeAddr(s), -1)
	for i := len(toks) - 2; i >= 0; i-- {
		w, n := toks[i], toks[i+1]
		if isWordToken(w) && len([]rune(w)) >= 3 && startsWithDigit(n) &&
			!addressNoise[w] && !officeWords[w] {
			return w + " " + n
		}
	}
	return ""
}

// queryVariants are fallbacks tried when the full address is not found.
func queryVariants(s string) []string {
	out := make([]string, 0, 3)
	seen := map[string]bool{}
	add := func(v string) {
		v = strings.TrimSpace(v)
		if v == "" || seen[normalizeAddr(v)] {
			return
		}
		seen[normalizeAddr(v)] = true
		out = append(out, v)
	}
	clean := cleanQuery(s)
	base := houseBase(s)
	if base != clean {
		// "Кутузова 25-14" means house 25, apartment 14: the geocoder has to
		// find the house, the apartment suffix only confuses it.
		add(base)
		add(clean)
	} else {
		add(clean)
		add(base)
	}
	add(streetHouse(s))
	return out
}

// houseBase drops the room/office suffix from a house number:
// "Киевский 5в-93" -> "Киевский 5в".
func houseBase(s string) string {
	return houseSuffixRe.ReplaceAllString(cleanQuery(s), "$1")
}

// addressTokens reduces an address to the words that identify it.
func addressTokens(s string) []string {
	s = parenRe.ReplaceAllString(s, " ")
	toks := addrTokenRe.FindAllString(s, -1)
	out := make([]string, 0, len(toks))
	for i := 0; i < len(toks); i++ {
		low := normalizeAddr(toks[i])
		next := ""
		if i+1 < len(toks) {
			next = normalizeAddr(toks[i+1])
		}
		if officeWords[next] || (officeWords[low] && isNumberToken(next)) {
			i++
			continue
		}
		if addressNoise[low] || officeWords[low] {
			continue
		}
		out = append(out, low)
	}
	return out
}

func tokensMatch(a, b string) bool {
	if a == b {
		return true
	}
	if len([]rune(a)) > len([]rune(b)) {
		a, b = b, a
	}
	if len([]rune(a)) < 4 {
		return false
	}
	return strings.HasPrefix(b, a)
}

// sameAddressText reports whether two pasted addresses describe the same
// place: at least two identifying words match ("Куйб" ~ "Куйбышевская",
// "Налог" ~ "налоговая"), numbers included.
func sameAddressText(a, b string) bool {
	ta, tb := addressTokens(a), addressTokens(b)
	if len(ta) == 0 || len(tb) == 0 {
		return false
	}
	used := make([]bool, len(ta))
	matches := 0
	for _, y := range tb {
		for i, x := range ta {
			if used[i] || !tokensMatch(x, y) {
				continue
			}
			used[i] = true
			matches++
			break
		}
	}
	return matches >= 2
}

// addressScore prefers addresses that still contain a street and house.
func addressScore(s string) int {
	sc := len([]rune(cleanQuery(s)))
	if streetHouse(s) != "" {
		sc += 1000
	}
	return sc
}

// addressPrefix returns the leading "street house" part of an address, so
// trailing notes ("код 20", "Вниз Елки") do not spoil the search.
func addressPrefix(s string) string {
	toks := addrTokenRe.FindAllString(s, -1)
	for i := 0; i+1 < len(toks); i++ {
		w, n := normalizeAddr(toks[i]), toks[i+1]
		if isWordToken(w) && len([]rune(w)) >= 3 && startsWithDigit(n) && !addressNoise[w] && !officeWords[w] {
			return strings.Join(toks[:i+2], " ")
		}
	}
	return ""
}

// stripTrailingNumbers drops number tokens from the end of an address.
func stripTrailingNumbers(s string) string {
	toks := strings.Fields(s)
	for len(toks) > 1 && startsWithDigit(toks[len(toks)-1]) {
		toks = toks[:len(toks)-1]
	}
	return strings.Join(toks, " ")
}

// suggestQueryVariants lists the spellings tried for address suggestions.
// The street-and-house prefix goes first: trailing notes ("код 20", "Вниз
// Елки") only spoil autocomplete, while "Артема 112-59" is the real address.
func suggestQueryVariants(s string) []string {
	out := make([]string, 0, 4)
	seen := map[string]bool{}
	add := func(v string) {
		v = strings.TrimSpace(v)
		if len([]rune(v)) < 2 || seen[normalizeAddr(v)] {
			return
		}
		seen[normalizeAddr(v)] = true
		out = append(out, v)
	}
	clean := cleanQuery(s)
	if p := addressPrefix(s); p != "" {
		add(p)
		add(houseBase(p))
	}
	add(clean)
	add(houseBase(s))
	add(stripTrailingNumbers(clean))
	if len(out) > 4 {
		out = out[:4]
	}
	return out
}
