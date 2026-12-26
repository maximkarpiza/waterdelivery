package geocode

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"net/http"
	"net/url"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode"

	"waterdelivery/desktop/internal/routesort/models"
)

var ErrNotFound = errors.New("address not found")

const (
	defaultPhotonURL       = "https://photon.komoot.io/api/"
	defaultNominatimURL    = "https://nominatim.openstreetmap.org/search"
	defaultGeoapifyURL     = "https://api.geoapify.com/v1/geocode/search"
	defaultAutocompleteURL = "https://api.geoapify.com/v1/geocode/autocomplete"
	photonInterval         = 150 * time.Millisecond
	nominatimInterval      = 1100 * time.Millisecond
	geoapifyInterval       = 250 * time.Millisecond
	geoapifyTimeout        = 6 * time.Second
	defaultTimeout         = 15 * time.Second
	photonLimit            = 8
	nominatimLimit         = 5
	geoapifyLimit          = 5
	suggestRadius          = 50000 // metres around the city centre for autocomplete
	suggestNearRadius      = 80000 // metres around a known point for suggestions
	suggestCacheTTL        = 5 * time.Minute
	suggestCacheSize       = 256
)

type Client struct {
	PhotonURL       string
	NominatimURL    string
	GeoapifyURL     string
	AutocompleteURL string
	GeoapifyKey     string
	UserAgent       string
	HTTP            *http.Client

	mu         sync.Mutex
	lastPhoton time.Time
	lastNomi   time.Time
	lastGeo    time.Time

	// centers caches city centres used to bias autocomplete results.
	centerMu sync.Mutex
	centers  map[string]models.Point

	// suggestCache keeps recent pick lists so re-typing is instant.
	suggestMu    sync.Mutex
	suggestCache map[string]suggestEntry
}

type suggestEntry struct {
	at     time.Time
	points []models.Point
}

func New(userAgent string) *Client {
	return &Client{
		PhotonURL:       defaultPhotonURL,
		NominatimURL:    defaultNominatimURL,
		AutocompleteURL: defaultAutocompleteURL,
		UserAgent:       userAgent,
		HTTP:            &http.Client{Timeout: defaultTimeout},
		centers:         map[string]models.Point{},
		suggestCache:    map[string]suggestEntry{},
	}
}

func (c *Client) Geocode(ctx context.Context, query string) (*models.Point, error) {
	p, _, err := c.GeocodeVariants(ctx, []string{query}, "", "")
	return p, err
}

// GeocodeCity resolves query and, when city is not empty, prefers a result
// that actually belongs to that city.
func (c *Client) GeocodeCity(ctx context.Context, query, city string) (*models.Point, error) {
	p, _, err := c.GeocodeVariants(ctx, []string{query}, city, "")
	return p, err
}

// GeocodeInCountry resolves query, restricting results to countryCode
// (ISO 3166-1 alpha-2). It is used to correct points that landed on a
// same-named city in another country.
func (c *Client) GeocodeInCountry(ctx context.Context, query, city, countryCode string) (*models.Point, error) {
	p, _, err := c.GeocodeVariants(ctx, []string{query}, city, countryCode)
	return p, err
}

// Suggest returns address candidates for a partial query, biased towards city
// so the «уточнить» dialog offers addresses in the user's area. With a
// Geoapify key it uses Geoapify autocomplete; without one it falls back to the
// free Photon service so the pick list still works out of the box.
func (c *Client) Suggest(ctx context.Context, text, city string, limit int) ([]models.Point, error) {
	return c.SuggestNear(ctx, text, city, nil, limit)
}

// SuggestNear is Suggest with an explicit bias point: coordinates of a place
// the user already works with (a warehouse or a found address). It keeps
// same-named cities apart — «Донецк» in Ukraine and «Донецк» in Russia.
// Geoapify autocomplete is the primary source (it knows house numbers).
// Photon is asked only when no key is configured or Geoapify found nothing,
// so one keystroke never floods the free public servers.
func (c *Client) SuggestNear(ctx context.Context, text, city string, near *models.Point, limit int) ([]models.Point, error) {
	text = strings.TrimSpace(text)
	if text == "" {
		return nil, nil
	}
	if limit <= 0 || limit > 8 {
		limit = 6
	}
	if cached, ok := c.cachedSuggest(text, city, near, limit); ok {
		return cached, nil
	}

	if c.GeoapifyKey != "" {
		points, gerr := c.suggestGeoapify(ctx, text, city, near, limit)
		if len(points) > 0 {
			c.storeSuggest(text, city, near, limit, points)
			return points, nil
		}
		if ctx.Err() != nil {
			return nil, ctx.Err()
		}
		fallback, perr := c.suggestPhoton(ctx, text, city, near, limit)
		if len(fallback) > 0 {
			c.storeSuggest(text, city, near, limit, fallback)
			return fallback, nil
		}
		if gerr != nil && perr != nil {
			return nil, gerr
		}
		c.storeSuggest(text, city, near, limit, nil)
		return nil, nil
	}

	points, err := c.suggestPhoton(ctx, text, city, near, limit)
	if err != nil {
		return nil, err
	}
	c.storeSuggest(text, city, near, limit, points)
	return points, nil
}

// SuggestPhoton returns Photon candidates only: a fast first response while the
// merged (Geoapify + Photon) list is still loading.
func (c *Client) SuggestPhoton(ctx context.Context, text, city string, near *models.Point, limit int) ([]models.Point, error) {
	text = strings.TrimSpace(text)
	if text == "" {
		return nil, nil
	}
	if limit <= 0 || limit > 8 {
		limit = 6
	}
	return c.suggestPhoton(ctx, text, city, near, limit)
}

// suggestGeoapify returns Geoapify autocomplete candidates around the bias.
func (c *Client) suggestGeoapify(ctx context.Context, text, city string, near *models.Point, limit int) ([]models.Point, error) {
	base := c.AutocompleteURL
	if base == "" {
		base = defaultAutocompleteURL
	}
	u := base + "?text=" + url.QueryEscape(text) +
		"&format=json&limit=" + strconv.Itoa(limit) +
		"&lang=ru&apiKey=" + url.QueryEscape(c.GeoapifyKey)
	center, hasCenter := c.cityCenter(ctx, city)
	if near != nil {
		center, hasCenter = *near, true
	}
	if hasCenter {
		// A hard circle keeps same-named streets in other cities out; the city
		// check below removes neighbouring towns that fall inside the circle.
		u += fmt.Sprintf("&filter=circle:%.6f,%.6f,%d", center.Lon, center.Lat, suggestRadius)
	}
	gctx, cancel := context.WithTimeout(ctx, geoapifyTimeout)
	defer cancel()
	resp, err := c.get(gctx, u, &c.lastGeo, geoapifyInterval)
	if err != nil {
		// The free plan throttles bursts; one short retry covers a 429 or a
		// dropped connection.
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(400 * time.Millisecond):
		}
		resp, err = c.get(gctx, u, &c.lastGeo, geoapifyInterval)
	}
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	var out struct {
		Results []geoapifyItem `json:"results"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, err
	}
	points := make([]models.Point, 0, limit)
	for _, it := range out.Results {
		if (it.Lat == 0 && it.Lon == 0) || it.Formatted == "" || !it.addressLevel() {
			continue
		}
		if city != "" && !geoapifyInCity(it, city) {
			continue
		}
		points = append(points, models.Point{
			Lat:         it.Lat,
			Lon:         it.Lon,
			Label:       it.Formatted,
			City:        firstNonEmpty(it.City, it.Town, it.Village, it.Municipality, it.Suburb, it.District),
			Country:     it.Country,
			CountryCode: strings.ToLower(it.CountryCode),
		})
		if len(points) >= limit {
			break
		}
	}
	return points, nil
}

// suggestPhoton offers address candidates from the free Photon service when no
// Geoapify key is configured, so a partial address typed in the «уточнить»
// dialog still gets a pick list. With a bias point, results are limited to the
// same country and sorted by distance to it, which keeps «Донецк» in Ukraine
// apart from «Донецк» in the Rostov region.
func (c *Client) suggestPhoton(ctx context.Context, text, city string, near *models.Point, limit int) ([]models.Point, error) {
	base := c.PhotonURL
	if base == "" {
		base = defaultPhotonURL
	}
	u := base + "?q=" + url.QueryEscape(text) + "&limit=" + strconv.Itoa(photonLimit)
	// A bias point the user already works with beats a city name: the same
	// name may belong to several towns in different countries.
	if near != nil {
		u += fmt.Sprintf("&lat=%.6f&lon=%.6f", near.Lat, near.Lon)
	} else if center, ok := c.photonCityCenter(ctx, city); ok {
		u += fmt.Sprintf("&lat=%.6f&lon=%.6f", center.Lat, center.Lon)
	}
	resp, err := c.get(ctx, u, &c.lastPhoton, photonInterval)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	var out photonResponse
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, err
	}
	type scored struct {
		point models.Point
		dist  float64
	}
	items := make([]scored, 0, len(out.Features))
	for _, f := range out.Features {
		if len(f.Geometry.Coordinates) < 2 {
			continue
		}
		p := models.Point{
			Lat:         f.Geometry.Coordinates[1],
			Lon:         f.Geometry.Coordinates[0],
			City:        firstNonEmpty(f.Properties.City, f.Properties.Town, f.Properties.Village, f.Properties.Municipality),
			Country:     f.Properties.Country,
			CountryCode: strings.ToLower(f.Properties.CountryCode),
		}
		if f.Properties.Street != "" {
			p.Label = strings.TrimSpace(f.Properties.Street + " " + f.Properties.Housenumber)
			if town := firstNonEmpty(f.Properties.City, f.Properties.Town, f.Properties.Village); town != "" {
				p.Label += ", " + town
			}
		} else {
			p.Label = f.Properties.Name
		}
		if p.Label == "" {
			continue
		}
		if near != nil {
			if near.CountryCode != "" && p.CountryCode != "" && !strings.EqualFold(p.CountryCode, near.CountryCode) {
				continue
			}
			d := metersBetween(near.Lat, near.Lon, p.Lat, p.Lon)
			if d > suggestNearRadius {
				continue
			}
			items = append(items, scored{point: p, dist: d})
			continue
		}
		if city != "" && !photonInCity(f, city) {
			continue
		}
		items = append(items, scored{point: p})
	}
	sort.Slice(items, func(i, j int) bool { return items[i].dist < items[j].dist })
	points := make([]models.Point, 0, limit)
	for _, it := range items {
		points = append(points, it.point)
		if len(points) >= limit {
			break
		}
	}
	return points, nil
}

// metersBetween is the great-circle distance in metres.
func metersBetween(lat1, lon1, lat2, lon2 float64) float64 {
	const earthRadius = 6371000.0
	rad := func(d float64) float64 { return d * 3.141592653589793 / 180 }
	dLat, dLon := rad(lat2-lat1), rad(lon2-lon1)
	h := math.Sin(dLat/2)*math.Sin(dLat/2) +
		math.Cos(rad(lat1))*math.Cos(rad(lat2))*math.Sin(dLon/2)*math.Sin(dLon/2)
	return 2 * earthRadius * math.Asin(math.Sqrt(h))
}

func suggestCacheKey(text, city string, near *models.Point, limit int) string {
	key := strings.ToLower(strings.TrimSpace(text)) + "|" + strings.ToLower(strings.TrimSpace(city))
	if near != nil {
		key += fmt.Sprintf("|%.3f,%.3f", near.Lat, near.Lon)
	}
	return key + fmt.Sprintf("|%d", limit)
}

func (c *Client) cachedSuggest(text, city string, near *models.Point, limit int) ([]models.Point, bool) {
	key := suggestCacheKey(text, city, near, limit)
	c.suggestMu.Lock()
	defer c.suggestMu.Unlock()
	e, ok := c.suggestCache[key]
	if !ok || time.Since(e.at) > suggestCacheTTL {
		return nil, false
	}
	return e.points, true
}

func (c *Client) storeSuggest(text, city string, near *models.Point, limit int, points []models.Point) {
	key := suggestCacheKey(text, city, near, limit)
	c.suggestMu.Lock()
	defer c.suggestMu.Unlock()
	if len(c.suggestCache) >= suggestCacheSize {
		c.suggestCache = map[string]suggestEntry{}
	}
	c.suggestCache[key] = suggestEntry{at: time.Now(), points: points}
}

// mergeSuggestions keeps the primary (address-aware) candidates first and adds
// secondary ones that describe a different place.
func mergeSuggestions(primary, extra []models.Point, limit int) []models.Point {
	out := make([]models.Point, 0, limit)
	add := func(list []models.Point) {
		for _, p := range list {
			if len(out) >= limit {
				return
			}
			dup := false
			for _, q := range out {
				if metersBetween(p.Lat, p.Lon, q.Lat, q.Lon) < 60 ||
					models.NormalizeKey(p.Label) == models.NormalizeKey(q.Label) {
					dup = true
					break
				}
			}
			if !dup {
				out = append(out, p)
			}
		}
	}
	add(primary)
	add(extra)
	return out
}

// photonCityCenter resolves and caches the coordinates of city for Photon
// suggestion biasing.
func (c *Client) photonCityCenter(ctx context.Context, city string) (models.Point, bool) {
	city = strings.TrimSpace(city)
	if city == "" {
		return models.Point{}, false
	}
	key := "photon:" + cityKey(city)
	c.centerMu.Lock()
	if p, ok := c.centers[key]; ok {
		c.centerMu.Unlock()
		return p, true
	}
	c.centerMu.Unlock()

	base := c.PhotonURL
	if base == "" {
		base = defaultPhotonURL
	}
	u := base + "?q=" + url.QueryEscape(city) + "&limit=1"
	resp, err := c.get(ctx, u, &c.lastPhoton, photonInterval)
	if err != nil {
		return models.Point{}, false
	}
	defer resp.Body.Close()
	var out photonResponse
	if json.NewDecoder(resp.Body).Decode(&out) != nil || len(out.Features) == 0 {
		return models.Point{}, false
	}
	f := out.Features[0]
	if len(f.Geometry.Coordinates) < 2 {
		return models.Point{}, false
	}
	p := models.Point{Lat: f.Geometry.Coordinates[1], Lon: f.Geometry.Coordinates[0]}
	c.centerMu.Lock()
	c.centers[key] = p
	c.centerMu.Unlock()
	return p, true
}

// cityCenter resolves and caches the coordinates of city for Geoapify
// autocomplete biasing. Failures are not cached so a transient error does not
// stick.
func (c *Client) cityCenter(ctx context.Context, city string) (models.Point, bool) {
	city = strings.TrimSpace(city)
	if city == "" || c.GeoapifyKey == "" {
		return models.Point{}, false
	}
	key := cityKey(city)
	c.centerMu.Lock()
	if p, ok := c.centers[key]; ok {
		c.centerMu.Unlock()
		return p, true
	}
	c.centerMu.Unlock()

	base := c.GeoapifyURL
	if base == "" {
		base = defaultGeoapifyURL
	}
	u := base + "?text=" + url.QueryEscape(city) +
		"&format=json&limit=1&lang=ru&apiKey=" + url.QueryEscape(c.GeoapifyKey)
	rctx, cancel := context.WithTimeout(ctx, geoapifyTimeout)
	defer cancel()
	resp, err := c.get(rctx, u, &c.lastGeo, geoapifyInterval)
	if err != nil {
		return models.Point{}, false
	}
	defer resp.Body.Close()
	var out struct {
		Results []geoapifyItem `json:"results"`
	}
	if json.NewDecoder(resp.Body).Decode(&out) != nil || len(out.Results) == 0 {
		return models.Point{}, false
	}
	p := models.Point{Lat: out.Results[0].Lat, Lon: out.Results[0].Lon}
	if p.Lat == 0 && p.Lon == 0 {
		return models.Point{}, false
	}
	c.centerMu.Lock()
	c.centers[key] = p
	c.centerMu.Unlock()
	return p, true
}

// GeocodeVariants tries every query variant with Geoapify first and only then
// falls back to OpenStreetMap, so a noisy address never pays the slow service.
// It returns the point and the index of the query that produced it. The point
// is marked Confident only on an exact match (requested city and house); a
// best-effort fallback comes back unmarked so the caller can ask the user for
// the exact address instead of routing on a guess.
func (c *Client) GeocodeVariants(ctx context.Context, queries []string, city, countryCode string) (*models.Point, int, error) {
	if len(queries) == 0 {
		return nil, -1, ErrNotFound
	}
	city = strings.TrimSpace(city)
	if city == "" {
		city = ExpectedCity(queries[0])
	}
	countryCode = strings.ToLower(strings.TrimSpace(countryCode))

	var geoFallback *models.Point
	geoFallbackIdx := 0
	var gerr error
	if c.GeoapifyKey != "" {
		for i, q := range queries {
			p, fb, err := c.geoapify(ctx, q, city, countryCode)
			if p != nil {
				p.Confident = true
				return p, i, nil
			}
			if geoFallback == nil && fb != nil {
				geoFallback = fb
				geoFallbackIdx = i
			}
			if err != nil && gerr == nil {
				gerr = err
			}
			if ctx.Err() != nil {
				return nil, -1, ctx.Err()
			}
		}
	}

	var fallback *models.Point
	fallbackIdx := 0
	var perr error
	osmQueries := queries
	if c.GeoapifyKey != "" && len(queries) > 1 {
		// Geoapify already tried every variant; ask OSM only about the most
		// specific one instead of paying its rate limit several times.
		osmQueries = queries[len(queries)-1:]
	}
	for i, q := range osmQueries {
		osmIdx := i
		if len(osmQueries) != len(queries) {
			osmIdx = len(queries) - 1
		}
		// Photon ignores city qualifiers and is often unavailable; it is only
		// used when Geoapify is not configured.
		if c.GeoapifyKey == "" {
			p, fb, err := c.photon(ctx, q, city, countryCode)
			if p != nil {
				p.Confident = true
				return p, osmIdx, nil
			}
			if fallback == nil && fb != nil {
				fallback = fb
				fallbackIdx = osmIdx
			}
			if err != nil && perr == nil {
				perr = err
			}
			if ctx.Err() != nil {
				return nil, -1, ctx.Err()
			}
		}
		p, fb, err := c.nominatim(ctx, q, city, countryCode)
		if p != nil {
			p.Confident = true
			return p, osmIdx, nil
		}
		if fallback == nil && fb != nil {
			fallback = fb
			fallbackIdx = osmIdx
		}
		if err != nil && perr == nil {
			perr = err
		}
		if ctx.Err() != nil {
			return nil, -1, ctx.Err()
		}
	}

	// Nothing matched the expected city. Keep the best street-level fallback so
	// the route is still built; the caller flags it as "другой город".
	if geoFallback != nil {
		return geoFallback, geoFallbackIdx, nil
	}
	if fallback != nil && countryCode == "" {
		return fallback, fallbackIdx, nil
	}
	if gerr != nil && perr != nil {
		return nil, -1, fmt.Errorf("geocode: geoapify: %v; nominatim: %w", gerr, perr)
	}
	return nil, -1, ErrNotFound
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

// addressLevel reports whether a result is a real place or street rather than
// just the city or region. Without this, "Будапештская 4-14" matches the city
// centre because the street itself is missing from the datasource.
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

// streetRelevant checks that the found street or place shares a meaningful
// word with the address, so a different street in the right city is rejected.
func streetRelevant(query string, it geoapifyItem) bool {
	part := query
	if i := strings.LastIndex(part, ","); i >= 0 {
		part = part[:i]
	}
	tokens := meaningfulWords(part)
	if len(tokens) == 0 {
		return true
	}
	hay := cityKey(it.Street + " " + it.Name)
	for _, t := range tokens {
		if strings.Contains(hay, t) {
			return true
		}
	}
	return false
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

// geoapify returns the best candidate in the requested city (if any) plus the
// first usable candidate as a fallback when no city matches.
func (c *Client) geoapify(ctx context.Context, query, city, countryCode string) (best, fallback *models.Point, err error) {
	base := c.GeoapifyURL
	if base == "" {
		base = defaultGeoapifyURL
	}
	u := base + "?text=" + url.QueryEscape(query) +
		"&format=json&limit=" + strconv.Itoa(geoapifyLimit) +
		"&lang=ru&apiKey=" + url.QueryEscape(c.GeoapifyKey)
	if countryCode != "" {
		u += "&filter=" + url.QueryEscape("countrycode:"+countryCode)
	}
	gctx, cancel := context.WithTimeout(ctx, geoapifyTimeout)
	defer cancel()
	resp, err := c.get(gctx, u, &c.lastGeo, geoapifyInterval)
	if err != nil && strings.Contains(err.Error(), "429") {
		// The free plan limits requests per second; one short retry is enough.
		select {
		case <-ctx.Done():
			return nil, nil, ctx.Err()
		case <-time.After(500 * time.Millisecond):
		}
		resp, err = c.get(gctx, u, &c.lastGeo, geoapifyInterval)
	}
	if err != nil {
		return nil, nil, err
	}
	defer resp.Body.Close()

	var out struct {
		Results []geoapifyItem `json:"results"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, nil, err
	}

	hasHouse := queryHasHouseNumber(query)
	for _, it := range out.Results {
		if it.Lat == 0 && it.Lon == 0 {
			continue
		}
		if !it.addressLevel() || !streetRelevant(query, it) {
			continue
		}
		label := it.Formatted
		if label == "" {
			label = strings.TrimSpace(it.Street + " " + it.Housenumber)
		}
		p := &models.Point{
			Lat:         it.Lat,
			Lon:         it.Lon,
			Label:       label,
			City:        firstNonEmpty(it.City, it.Town, it.Village, it.Municipality, it.Suburb, it.District),
			Country:     it.Country,
			CountryCode: strings.ToLower(it.CountryCode),
		}
		countryOK := countryCode == "" || p.CountryCode == countryCode
		cityOK := city == "" || geoapifyInCity(it, city)
		if fallback == nil && countryOK {
			fallback = p
		}
		// A house number in the query is not satisfied by a street-level result;
		// keep it as a fallback and let the house-level variants try first.
		if countryOK && cityOK && (!hasHouse || it.Housenumber != "") {
			return p, fallback, nil
		}
	}
	return nil, fallback, nil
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

// CityMatches reports whether a resolved city is the expected one. Empty
// values match anything: older cache rows may lack a city. Comparison is by
// whole words so that "Донецк" does not match "Донецкая область".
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

type photonFeature struct {
	Geometry struct {
		Coordinates []float64 `json:"coordinates"`
	} `json:"geometry"`
	Properties struct {
		Name         string `json:"name"`
		Street       string `json:"street"`
		Housenumber  string `json:"housenumber"`
		City         string `json:"city"`
		Town         string `json:"town"`
		Village      string `json:"village"`
		Municipality string `json:"municipality"`
		District     string `json:"district"`
		County       string `json:"county"`
		State        string `json:"state"`
		Country      string `json:"country"`
		CountryCode  string `json:"countrycode"`
	} `json:"properties"`
}

type photonResponse struct {
	Features []photonFeature `json:"features"`
}

// photon returns the best candidate in the requested city (if any) plus the
// first usable candidate as a fallback when no city matches.
func (c *Client) photon(ctx context.Context, query, city, countryCode string) (best, fallback *models.Point, err error) {
	base := c.PhotonURL
	if base == "" {
		base = defaultPhotonURL
	}
	u := base + "?q=" + url.QueryEscape(query) + "&limit=" + strconv.Itoa(photonLimit)
	resp, err := c.get(ctx, u, &c.lastPhoton, photonInterval)
	if err != nil {
		return nil, nil, err
	}
	defer resp.Body.Close()

	var out photonResponse
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, nil, err
	}

	for _, f := range out.Features {
		if len(f.Geometry.Coordinates) < 2 {
			continue
		}
		p := &models.Point{
			Lat:         f.Geometry.Coordinates[1],
			Lon:         f.Geometry.Coordinates[0],
			City:        firstNonEmpty(f.Properties.City, f.Properties.Town, f.Properties.Village, f.Properties.Municipality),
			Country:     f.Properties.Country,
			CountryCode: strings.ToLower(f.Properties.CountryCode),
		}
		if f.Properties.Street != "" {
			p.Label = strings.TrimSpace(f.Properties.Street + " " + f.Properties.Housenumber)
		} else {
			p.Label = f.Properties.Name
		}
		if fallback == nil && (countryCode == "" || p.CountryCode == countryCode) {
			fallback = p
		}
		if (city == "" || photonInCity(f, city)) &&
			(countryCode == "" || strings.EqualFold(p.CountryCode, countryCode)) {
			return p, fallback, nil
		}
	}
	return nil, fallback, nil
}

func photonInCity(f photonFeature, city string) bool {
	return fieldMatches(f.Properties.City, city) ||
		fieldMatches(f.Properties.Town, city) ||
		fieldMatches(f.Properties.Village, city) ||
		fieldMatches(f.Properties.Municipality, city) ||
		fieldMatches(f.Properties.District, city) ||
		fieldMatches(f.Properties.County, city) ||
		fieldMatches(f.Properties.State, city)
}

// ExpectedCity extracts a city from the tail of a free-form address such as
// "Мира 3е-43, Донецк". It returns "" when the tail does not look like a city.
func ExpectedCity(query string) string {
	i := strings.LastIndex(query, ",")
	if i < 0 {
		return ""
	}
	tail := strings.TrimSpace(query[i+1:])
	if !looksLikeCity(tail) {
		return ""
	}
	return tail
}

func looksLikeCity(s string) bool {
	if len([]rune(s)) < 3 {
		return false
	}
	for _, r := range s {
		if unicode.IsDigit(r) {
			return false
		}
		if !unicode.IsLetter(r) && r != ' ' && r != '-' && r != '.' {
			return false
		}
	}
	switch cityKey(s) {
	case "ул", "улица", "пер", "переулок", "пр", "проспект", "просп",
		"бул", "бульвар", "пл", "площадь", "ш", "шоссе", "наб", "набережная",
		"кв", "квартира", "дом", "д", "корп", "корпус", "стр", "строение":
		return false
	}
	return true
}

// fieldMatches is like CityMatches but an empty field never matches.
func fieldMatches(field, expected string) bool {
	if field == "" {
		return false
	}
	return CityMatches(field, expected)
}

type nominatimItem struct {
	Lat         string `json:"lat"`
	Lon         string `json:"lon"`
	DisplayName string `json:"display_name"`
	Address     struct {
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

func (c *Client) nominatim(ctx context.Context, query, city, countryCode string) (best, fallback *models.Point, err error) {
	base := c.NominatimURL
	if base == "" {
		base = defaultNominatimURL
	}
	u := base + "?q=" + url.QueryEscape(query) +
		"&format=jsonv2&limit=" + strconv.Itoa(nominatimLimit) +
		"&addressdetails=1&accept-language=ru"
	if countryCode != "" {
		u += "&countrycodes=" + url.QueryEscape(countryCode)
	}
	resp, err := c.get(ctx, u, &c.lastNomi, nominatimInterval)
	if err != nil {
		return nil, nil, err
	}
	defer resp.Body.Close()

	var out []nominatimItem
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, nil, err
	}

	for _, it := range out {
		p, err := it.point()
		if err != nil {
			continue
		}
		if fallback == nil && (countryCode == "" || strings.EqualFold(p.CountryCode, countryCode)) {
			fallback = p
		}
		if city == "" || nominatimInCity(it, city) {
			return p, fallback, nil
		}
	}
	return nil, fallback, nil
}

func (it nominatimItem) point() (*models.Point, error) {
	lat, err := strconv.ParseFloat(it.Lat, 64)
	if err != nil {
		return nil, err
	}
	lon, err := strconv.ParseFloat(it.Lon, 64)
	if err != nil {
		return nil, err
	}
	return &models.Point{
		Lat:         lat,
		Lon:         lon,
		Label:       it.DisplayName,
		City:        firstNonEmpty(it.Address.City, it.Address.Town, it.Address.Village, it.Address.Municipality),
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

func (c *Client) get(ctx context.Context, u string, last *time.Time, interval time.Duration) (*http.Response, error) {
	if err := c.gate(ctx, last, interval); err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("User-Agent", c.UserAgent)
	resp, err := c.httpClient().Do(req)
	if err != nil {
		return nil, err
	}
	if resp.StatusCode != http.StatusOK {
		resp.Body.Close()
		return nil, fmt.Errorf("unexpected status %s", resp.Status)
	}
	return resp, nil
}

func (c *Client) httpClient() *http.Client {
	if c.HTTP != nil {
		return c.HTTP
	}
	return &http.Client{Timeout: defaultTimeout}
}

func (c *Client) gate(ctx context.Context, last *time.Time, interval time.Duration) error {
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

func firstNonEmpty(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}
