package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"net/url"
	"os"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode"
)

// Точка маршрута, найденная геокодером.
type Point struct {
	Lat         float64 `json:"lat"`
	Lon         float64 `json:"lon"`
	Label       string  `json:"label"`
	City        string  `json:"city,omitempty"`
	Country     string  `json:"country,omitempty"`
	CountryCode string  `json:"countryCode,omitempty"`
	// Confident — точное совпадение (дом и город подтверждены); примерные
	// результаты не маршрутизируются, а уходят в «уточнить».
	Confident bool `json:"confident,omitempty"`
}

type LatLng struct {
	Lat float64 `json:"lat"`
	Lon float64 `json:"lon"`
}

// Leg — участок между соседними точками маршрута.
type Leg struct {
	Duration float64 `json:"duration"`
	Distance float64 `json:"distance"`
}

type Route struct {
	Geometry []LatLng `json:"geometry"`
	Legs     []Leg    `json:"legs"`
}

type Trip struct {
	Order    []int
	Geometry []LatLng
	Legs     []Leg
}

// ---------- кэш координат в SQLite ----------

// EnsureGeocodeCache создаёт таблицу кэша геокодера.
type GeoDB struct { sql *sql.DB }

func (d *GeoDB) EnsureGeocodeCache() error {
	_, err := d.sql.Exec(`CREATE TABLE IF NOT EXISTS geocode_cache(
		query TEXT PRIMARY KEY,
		lat REAL NOT NULL,
		lon REAL NOT NULL,
		label TEXT NOT NULL DEFAULT '',
		updated_at INTEGER NOT NULL
	)`)
	return err
}

func normalizeGeoKey(s string) string {
	s = strings.ToLower(strings.TrimSpace(s))
	s = strings.ReplaceAll(s, "ё", "е")
	return strings.Join(strings.Fields(s), " ")
}

func (d *GeoDB) cachedGeoPoint(query string) (*Point, bool) {
	var lat, lon float64
	var label string
	err := d.sql.QueryRow(`SELECT lat,lon,label FROM geocode_cache WHERE query=?`, query).Scan(&lat, &lon, &label)
	if err != nil {
		return nil, false
	}
	return &Point{Lat: lat, Lon: lon, Label: label, Confident: true}, true
}

func (d *GeoDB) saveGeoPoint(query string, p Point) {
	_, _ = d.sql.Exec(`INSERT INTO geocode_cache(query,lat,lon,label,updated_at) VALUES(?,?,?,?,?)
		ON CONFLICT(query) DO UPDATE SET lat=excluded.lat, lon=excluded.lon, label=excluded.label, updated_at=excluded.updated_at`,
		query, p.Lat, p.Lon, p.Label, time.Now().UnixMilli())
}

// ---------- интерфейсы геокодера и маршрутизатора ----------

var ErrGeoNotFound = errors.New("адрес не найден")

// GeoResolver ищет координаты по одному варианту запроса. Возвращает точку
// с Confident=false, если найдено неточно, и ErrGeoNotFound, если не найдено.
type GeoResolver interface {
	Resolve(ctx context.Context, query, city string) (*Point, error)
}

// RouteRouter — интерфейс OSRM (в тестах подменяется фейком).
type RouteRouter interface {
	FindTrip(ctx context.Context, pts []Point, roundtrip bool, source, destination string) (*Trip, error)
	TableDurations(ctx context.Context, pts []Point) ([][]float64, error)
	BuildRoute(ctx context.Context, pts []Point) (*Route, error)
}

// ---------- адресная логика ----------

var (
	addrTokenRe   = regexp.MustCompile(`[\p{L}\p{N}]+(?:[-/][\p{L}\p{N}]+)*`)
	parenRe       = regexp.MustCompile(`\([^)]*\)`)
	houseSuffixRe = regexp.MustCompile(`(\d+\p{L}?)-\d+`)
)

// addressNoise — слова, описывающие тип объекта, а не сам адрес.
var addressNoise = map[string]bool{
	"улица": true, "ул": true, "проспект": true, "просп": true, "пр": true,
	"переулок": true, "пер": true, "бульвар": true, "бул": true, "площадь": true, "пл": true,
	"проезд": true, "шоссе": true, "ш": true, "набережная": true, "наб": true,
	"микрорайон": true, "мкр": true, "квартал": true, "район": true, "город": true, "г": true,
	"поселок": true, "пос": true, "село": true, "деревня": true, "станица": true,
	"корпус": true, "корп": true, "строение": true, "стр": true, "владение": true, "вл": true,
}

// officeWords — номер помещения, офиса или квартиры, не входящий в адрес улицы.
var officeWords = map[string]bool{
	"ап": true, "апп": true, "апартаменты": true, "квартира": true, "кв": true,
	"офис": true, "оф": true, "кабинет": true, "каб": true, "комната": true,
	"комн": true, "ком": true, "помещение": true, "пом": true, "павильон": true,
	"пав": true, "бутик": true, "секция": true, "секц": true, "этаж": true,
	"подъезд": true, "подьезд": true,
}

// roomSuffixWords — сокращения, которые могут стоять после номера помещения
// («405 Ап»), поэтому число перед ними — номер помещения, а не дома.
var roomSuffixWords = map[string]bool{
	"ап": true, "апп": true, "апартаменты": true,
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

// cleanQuery убирает «кв/офис/этаж/подъезд/ап» и скобки, чтобы геокодер
// получил «Соловьяненко 115а» вместо «Соловьяненко 115а 405 Ап».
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
		if roomSuffixWords[next] || (officeWords[low] && isNumberToken(next)) {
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

// streetHouse возвращает крайнюю справа пару «улица дом».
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

// houseBase убирает суффикс квартиры у номера дома: «Киевский 5в-93» → «Киевский 5в».
func houseBase(s string) string {
	return houseSuffixRe.ReplaceAllString(cleanQuery(s), "$1")
}

// queryVariants — варианты запроса: полный очищенный, дом без квартиры,
// «улица + дом».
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
		add(base)
		add(clean)
	} else {
		add(clean)
		add(base)
	}
	add(streetHouse(s))
	return out
}

// addressTokens сводит адрес к словам, которые его идентифицируют.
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
		if roomSuffixWords[next] || (officeWords[low] && isNumberToken(next)) {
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

// sameAddressText — два адреса описывают одно место (минимум два общих слова).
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

// addressScore предпочитает адреса, в которых есть улица и дом.
func addressScore(s string) int {
	sc := len([]rune(cleanQuery(s)))
	if streetHouse(s) != "" {
		sc += 1000
	}
	return sc
}

func firstAddressToken(addr string) string {
	toks := addressTokens(addr)
	if len(toks) == 0 {
		return ""
	}
	return toks[0]
}

func withCity(q, city string) string {
	city = strings.TrimSpace(city)
	if city == "" {
		return q
	}
	if strings.Contains(normalizeAddr(q), normalizeAddr(city)) {
		return q
	}
	return q + ", " + city
}

// metersBetween — расстояние по формуле равнопромежуточной проекции (метры),
// достаточно точное для группировки остановов.
func metersBetween(a, b Point) float64 {
	dy := (b.Lat - a.Lat) * 110540
	dx := (b.Lon - a.Lon) * 111320 * math.Cos(a.Lat*math.Pi/180)
	return math.Hypot(dx, dy)
}

// ---------- геокодер (Geoapify / Nominatim) ----------

const (
	defaultGeoapifyURL  = "https://api.geoapify.com/v1/geocode/search"
	defaultNominatimURL = "https://nominatim.openstreetmap.org/search"
	geocoderUserAgent   = "WaterDelivery/0.1 (route planner)"
	nominatimInterval   = 1100 * time.Millisecond
	geoapifyInterval    = 250 * time.Millisecond
	geoHTTPTimeout      = 15 * time.Second
	nominatimLimit      = 5
	geoapifyLimit       = 5
)

type GeoClient struct {
	GeoapifyURL  string
	NominatimURL string
	GeoapifyKey  string
	UserAgent    string
	HTTP         *http.Client
	Cache        *GeoDB

	mu       sync.Mutex
	lastNomi time.Time
	lastGeo  time.Time
}

func NewGeoClient(db *sql.DB, geoapifyKey string) *GeoClient {
	var cache *GeoDB
	if db != nil {
		cache = &GeoDB{sql: db}
		_ = cache.EnsureGeocodeCache()
	}
	key := strings.TrimSpace(geoapifyKey)
	if key == "" {
		key = strings.TrimSpace(os.Getenv("GEOAPIFY_API_KEY"))
	}
	return &GeoClient{
		GeoapifyURL:  defaultGeoapifyURL,
		NominatimURL: defaultNominatimURL,
		GeoapifyKey:  key,
		UserAgent:    geocoderUserAgent,
		HTTP:         &http.Client{Timeout: geoHTTPTimeout},
		Cache:        cache,
	}
}

func (c *GeoClient) Resolve(ctx context.Context, query, city string) (*Point, error) {
	query = strings.TrimSpace(query)
	if query == "" {
		return nil, ErrGeoNotFound
	}
	key := normalizeGeoKey(query)
	if c.Cache != nil {
		if p, ok := c.Cache.cachedGeoPoint(key); ok {
			return p, nil
		}
	}

	var fallback *Point
	var lastErr error
	if c.GeoapifyKey != "" {
		p, fb, err := c.geoapify(ctx, query, city)
		if p != nil {
			if c.Cache != nil {
				c.Cache.saveGeoPoint(key, *p)
			}
			return p, nil
		}
		if fb != nil {
			fallback = fb
		}
		if err != nil {
			lastErr = err
		}
		if ctx.Err() != nil {
			return nil, ctx.Err()
		}
	}

	p, fb, err := c.nominatim(ctx, query, city)
	if p != nil {
		if c.Cache != nil {
			c.Cache.saveGeoPoint(key, *p)
		}
		return p, nil
	}
	if fallback == nil && fb != nil {
		fallback = fb
	}
	if err != nil {
		lastErr = err
	}
	if fallback != nil {
		fallback.Confident = false
		return fallback, nil
	}
	if lastErr != nil {
		return nil, lastErr
	}
	return nil, ErrGeoNotFound
}

func queryHasHouseNumber(query string) bool {
	return strings.IndexFunc(query, unicode.IsDigit) >= 0
}

type geoapifyItem struct {
	Lat          float64 `json:"lat"`
	Lon          float64 `json:"lon"`
	Formatted    string  `json:"formatted"`
	Name         string  `json:"name"`
	ResultType   string  `json:"result_type"`
	Street       string  `json:"street"`
	Housenumber  string  `json:"housenumber"`
	City         string  `json:"city"`
	Town         string  `json:"town"`
	Village      string  `json:"village"`
	Municipality string  `json:"municipality"`
	District     string  `json:"district"`
	Suburb       string  `json:"suburb"`
	County       string  `json:"county"`
	State        string  `json:"state"`
	Country      string  `json:"country"`
	CountryCode  string  `json:"country_code"`
}

func (it geoapifyItem) addressLevel() bool {
	if it.Street != "" || it.Housenumber != "" {
		return true
	}
	switch it.ResultType {
	case "city", "county", "state", "country", "region", "locality":
		return false
	}
	return it.ResultType != "" || it.Name != ""
}

func cityKey(s string) string {
	s = strings.ToLower(strings.TrimSpace(s))
	s = strings.ReplaceAll(s, "ё", "е")
	s = strings.Map(func(r rune) rune {
		switch r {
		case '.', ',', '-', '(', ')', '"', '\'':
			return ' '
		}
		return r
	}, s)
	return strings.Join(strings.Fields(s), " ")
}

var streetTypeWords = map[string]bool{
	"улица": true, "проспект": true, "переулок": true, "бульвар": true,
	"площадь": true, "шоссе": true, "проезд": true, "набережная": true,
	"микрорайон": true, "квартал": true, "район": true, "поселок": true,
	"город": true, "село": true, "деревня": true, "станция": true,
	"корпус": true, "квартира": true, "строение": true, "владение": true,
}

func meaningfulWords(s string) []string {
	out := make([]string, 0, 4)
	for _, w := range strings.Fields(cityKey(s)) {
		if len([]rune(w)) < 4 || streetTypeWords[w] {
			continue
		}
		if strings.IndexFunc(w, unicode.IsDigit) >= 0 {
			continue
		}
		out = append(out, w)
	}
	return out
}

// CityMatches — совпадение города по целым словам (пустое значение подходит).
func CityMatches(resolved, expected string) bool {
	if expected == "" || resolved == "" {
		return true
	}
	a := strings.Fields(cityKey(resolved))
	b := strings.Fields(cityKey(expected))
	if len(a) == 0 || len(b) == 0 {
		return true
	}
	if strings.Join(a, " ") == strings.Join(b, " ") {
		return true
	}
	for _, x := range a {
		for _, y := range b {
			if x == y {
				return true
			}
		}
	}
	return false
}

func fieldMatches(field, expected string) bool {
	if field == "" {
		return false
	}
	return CityMatches(field, expected)
}

func streetRelevant(query, street, name string) bool {
	part := query
	if i := strings.LastIndex(part, ","); i >= 0 {
		part = part[:i]
	}
	tokens := meaningfulWords(part)
	if len(tokens) == 0 {
		return true
	}
	hay := cityKey(street + " " + name)
	for _, t := range tokens {
		if strings.Contains(hay, t) {
			return true
		}
	}
	return false
}

func geoapifyInCity(it geoapifyItem, city string) bool {
	return fieldMatches(it.City, city) ||
		fieldMatches(it.Town, city) ||
		fieldMatches(it.Village, city) ||
		fieldMatches(it.Municipality, city) ||
		fieldMatches(it.Suburb, city) ||
		fieldMatches(it.District, city) ||
		fieldMatches(it.County, city) ||
		fieldMatches(it.State, city)
}

func (c *GeoClient) geoapify(ctx context.Context, query, city string) (best, fallback *Point, err error) {
	base := c.GeoapifyURL
	if base == "" {
		base = defaultGeoapifyURL
	}
	u := base + "?text=" + url.QueryEscape(query) +
		"&format=json&limit=" + strconv.Itoa(geoapifyLimit) +
		"&lang=ru&apiKey=" + url.QueryEscape(c.GeoapifyKey)
	data, err := c.get(ctx, u, &c.lastGeo, geoapifyInterval)
	if err != nil {
		return nil, nil, err
	}
	var out struct {
		Results []geoapifyItem `json:"results"`
	}
	if err := json.Unmarshal(data, &out); err != nil {
		return nil, nil, err
	}
	hasHouse := queryHasHouseNumber(query)
	for _, it := range out.Results {
		if it.Lat == 0 && it.Lon == 0 {
			continue
		}
		if !it.addressLevel() || !streetRelevant(query, it.Street, it.Name) {
			continue
		}
		label := it.Formatted
		if label == "" {
			label = strings.TrimSpace(it.Street + " " + it.Housenumber)
		}
		p := &Point{
			Lat:         it.Lat,
			Lon:         it.Lon,
			Label:       label,
			City:        firstNonEmptyString(it.City, it.Town, it.Village, it.Municipality, it.Suburb, it.District),
			Country:     it.Country,
			CountryCode: strings.ToLower(it.CountryCode),
		}
		cityOK := city == "" || geoapifyInCity(it, city)
		if fallback == nil && cityOK {
			fallback = p
		}
		if cityOK && (!hasHouse || it.Housenumber != "") {
			p.Confident = true
			return p, fallback, nil
		}
	}
	return nil, fallback, nil
}

type nominatimItem struct {
	Lat         string `json:"lat"`
	Lon         string `json:"lon"`
	DisplayName string `json:"display_name"`
	Class       string `json:"class"`
	Type        string `json:"type"`
	Address     struct {
		HouseNumber  string `json:"house_number"`
		Road         string `json:"road"`
		City         string `json:"city"`
		Town         string `json:"town"`
		Village      string `json:"village"`
		Municipality string `json:"municipality"`
		CityDistrict string `json:"city_district"`
		County       string `json:"county"`
		State        string `json:"state"`
		Country      string `json:"country"`
		CountryCode  string `json:"country_code"`
	} `json:"address"`
}

func (it nominatimItem) point() (*Point, error) {
	lat, err := strconv.ParseFloat(it.Lat, 64)
	if err != nil {
		return nil, err
	}
	lon, err := strconv.ParseFloat(it.Lon, 64)
	if err != nil {
		return nil, err
	}
	return &Point{
		Lat:         lat,
		Lon:         lon,
		Label:       it.DisplayName,
		City:        firstNonEmptyString(it.Address.City, it.Address.Town, it.Address.Village, it.Address.Municipality),
		Country:     it.Address.Country,
		CountryCode: strings.ToLower(it.Address.CountryCode),
	}, nil
}

func nominatimInCity(it nominatimItem, city string) bool {
	return fieldMatches(it.Address.City, city) ||
		fieldMatches(it.Address.Town, city) ||
		fieldMatches(it.Address.Village, city) ||
		fieldMatches(it.Address.Municipality, city) ||
		fieldMatches(it.Address.CityDistrict, city) ||
		fieldMatches(it.Address.County, city) ||
		fieldMatches(it.Address.State, city)
}

func (c *GeoClient) nominatim(ctx context.Context, query, city string) (best, fallback *Point, err error) {
	base := c.NominatimURL
	if base == "" {
		base = defaultNominatimURL
	}
	u := base + "?format=json&addressdetails=1&limit=" + strconv.Itoa(nominatimLimit) +
		"&accept-language=ru&q=" + url.QueryEscape(query)
	data, err := c.get(ctx, u, &c.lastNomi, nominatimInterval)
	if err != nil {
		return nil, nil, err
	}
	var out []nominatimItem
	if err := json.Unmarshal(data, &out); err != nil {
		return nil, nil, err
	}
	hasHouse := queryHasHouseNumber(query)
	for _, it := range out {
		p, err := it.point()
		if err != nil || (p.Lat == 0 && p.Lon == 0) {
			continue
		}
		if fallback == nil {
			fallback = p
		}
		cityOK := city == "" || nominatimInCity(it, city)
		houseOK := !hasHouse || it.Address.HouseNumber != ""
		if !cityOK || !houseOK {
			continue
		}
		if !streetRelevant(query, it.Address.Road, it.DisplayName) {
			continue
		}
		p.Confident = true
		return p, fallback, nil
	}
	return nil, fallback, nil
}

func (c *GeoClient) get(ctx context.Context, u string, last *time.Time, interval time.Duration) ([]byte, error) {
	if err := c.gate(ctx, last, interval); err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return nil, err
	}
	if c.UserAgent != "" {
		req.Header.Set("User-Agent", c.UserAgent)
	}
	resp, err := c.HTTP.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		_, _ = io.Copy(io.Discard, resp.Body)
		return nil, fmt.Errorf("geocoder: http %d", resp.StatusCode)
	}
	return io.ReadAll(io.LimitReader(resp.Body, 4<<20))
}

func (c *GeoClient) gate(ctx context.Context, last *time.Time, interval time.Duration) error {
	c.mu.Lock()
	defer c.mu.Unlock()
	if d := interval - time.Since(*last); d > 0 {
		t := time.NewTimer(d)
		defer t.Stop()
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-t.C:
		}
	}
	*last = time.Now()
	return nil
}

func firstNonEmptyString(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}

// ---------- OSRM ----------

type OSRMClient struct {
	Bases     []string
	UserAgent string
	HTTP      *http.Client
}

func NewOSRMClient() *OSRMClient {
	return &OSRMClient{
		Bases: []string{
			"https://routing.openstreetmap.de/routed-car",
			"https://router.project-osrm.org",
		},
		UserAgent: geocoderUserAgent,
		HTTP:      &http.Client{Timeout: 30 * time.Second},
	}
}

func osrmCoords(pts []Point) string {
	var b strings.Builder
	for i, p := range pts {
		if i > 0 {
			b.WriteByte(';')
		}
		fmt.Fprintf(&b, "%.6f,%.6f", p.Lon, p.Lat)
	}
	return b.String()
}

func (c *OSRMClient) get(ctx context.Context, u string) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return nil, err
	}
	if c.UserAgent != "" {
		req.Header.Set("User-Agent", c.UserAgent)
	}
	resp, err := c.HTTP.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		_, _ = io.Copy(io.Discard, resp.Body)
		return nil, fmt.Errorf("osrm: http %d", resp.StatusCode)
	}
	return io.ReadAll(io.LimitReader(resp.Body, 32<<20))
}

// FindTrip — оптимизация порядка объезда через OSRM /trip.
func (c *OSRMClient) FindTrip(ctx context.Context, pts []Point, roundtrip bool, source, destination string) (*Trip, error) {
	if len(pts) < 2 {
		return &Trip{Order: []int{0}}, nil
	}
	path := osrmCoords(pts)
	query := "?overview=full&geometries=geojson&steps=false"
	if roundtrip {
		query += "&roundtrip=true"
	} else {
		query += "&roundtrip=false&source=" + source + "&destination=" + destination
	}
	for _, base := range c.Bases {
		data, err := c.get(ctx, base+"/trip/v1/driving/"+path+query)
		if err != nil {
			continue
		}
		var resp struct {
			Code      string `json:"code"`
			Waypoints []struct {
				WaypointIndex int `json:"waypoint_index"`
			} `json:"waypoints"`
			Trips []struct {
				Geometry struct {
					Coordinates [][2]float64 `json:"coordinates"`
				} `json:"geometry"`
				Legs []Leg `json:"legs"`
			} `json:"trips"`
		}
		if json.Unmarshal(data, &resp) != nil || resp.Code != "Ok" || len(resp.Trips) == 0 ||
			len(resp.Waypoints) != len(pts) {
			continue
		}
		out := &Trip{Order: make([]int, len(pts)), Legs: resp.Trips[0].Legs}
		for i, w := range resp.Waypoints {
			if w.WaypointIndex < 0 || w.WaypointIndex >= len(pts) {
				return nil, fmt.Errorf("osrm: bad trip order")
			}
			out.Order[w.WaypointIndex] = i
		}
		for _, p := range resp.Trips[0].Geometry.Coordinates {
			out.Geometry = append(out.Geometry, LatLng{Lat: p[1], Lon: p[0]})
		}
		return out, nil
	}
	return nil, fmt.Errorf("серверы маршрутизации недоступны")
}

// TableDurations — матрица времени в пути (секунды) через OSRM /table.
func (c *OSRMClient) TableDurations(ctx context.Context, pts []Point) ([][]float64, error) {
	if len(pts) < 2 {
		return nil, fmt.Errorf("osrm: matrix needs at least two points")
	}
	path := osrmCoords(pts)
	for _, base := range c.Bases {
		data, err := c.get(ctx, base+"/table/v1/driving/"+path+"?annotations=duration")
		if err != nil {
			continue
		}
		var resp struct {
			Code      string      `json:"code"`
			Durations [][]float64 `json:"durations"`
		}
		if json.Unmarshal(data, &resp) != nil || resp.Code != "Ok" || len(resp.Durations) != len(pts) {
			continue
		}
		return resp.Durations, nil
	}
	return nil, fmt.Errorf("серверы маршрутизации недоступны")
}

// BuildRoute — геометрия и плечи по заданному порядку точек через OSRM /route.
func (c *OSRMClient) BuildRoute(ctx context.Context, pts []Point) (*Route, error) {
	if len(pts) < 2 {
		return &Route{}, nil
	}
	path := osrmCoords(pts)
	for _, base := range c.Bases {
		data, err := c.get(ctx, base+"/route/v1/driving/"+path+"?overview=full&geometries=geojson&steps=false")
		if err != nil {
			continue
		}
		var resp struct {
			Code   string `json:"code"`
			Routes []struct {
				Geometry struct {
					Coordinates [][2]float64 `json:"coordinates"`
				} `json:"geometry"`
				Legs []Leg `json:"legs"`
			} `json:"routes"`
		}
		if json.Unmarshal(data, &resp) != nil || resp.Code != "Ok" || len(resp.Routes) == 0 {
			continue
		}
		out := &Route{Legs: resp.Routes[0].Legs}
		for _, p := range resp.Routes[0].Geometry.Coordinates {
			out.Geometry = append(out.Geometry, LatLng{Lat: p[1], Lon: p[0]})
		}
		return out, nil
	}
	return nil, fmt.Errorf("серверы маршрутизации недоступны")
}
