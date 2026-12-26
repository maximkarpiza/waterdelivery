package geocode

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"
)

func photonServer(t *testing.T, status int, body string) *httptest.Server {
	t.Helper()
	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("User-Agent") == "" {
			t.Errorf("missing User-Agent")
		}
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(status)
		w.Write([]byte(body))
	}))
}

func TestPhotonFound(t *testing.T) {
	srv := photonServer(t, http.StatusOK, `{
		"features": [{
			"geometry": {"coordinates": [37.6173, 55.7558]},
			"properties": {"street": "Тверская", "housenumber": "1", "city": "Москва", "country": "Россия"}
		}]
	}`)
	defer srv.Close()

	c := New("test-agent")
	c.PhotonURL = srv.URL + "/api/"

	p, err := c.Geocode(context.Background(), "Москва, Тверская 1")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if p.Lat != 55.7558 || p.Lon != 37.6173 {
		t.Errorf("coords = %v,%v", p.Lat, p.Lon)
	}
	if p.Label != "Тверская 1" {
		t.Errorf("label = %q", p.Label)
	}
	if p.City != "Москва" || p.Country != "Россия" {
		t.Errorf("city/country = %q/%q", p.City, p.Country)
	}
}

func TestPhotonEmptyNominatimFound(t *testing.T) {
	photon := photonServer(t, http.StatusOK, `{"features": []}`)
	defer photon.Close()
	nominatim := photonServer(t, http.StatusOK, `[{
		"lat": "55.7558", "lon": "37.6173", "display_name": "Москва, Тверская улица, 1",
		"address": {"city": "Москва", "country": "Россия"}
	}]`)
	defer nominatim.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL
	c.NominatimURL = nominatim.URL

	p, err := c.Geocode(context.Background(), "Москва, Тверская 1")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if p.Lat != 55.7558 || p.Lon != 37.6173 {
		t.Errorf("coords = %v,%v", p.Lat, p.Lon)
	}
	if p.Label != "Москва, Тверская улица, 1" {
		t.Errorf("label = %q", p.Label)
	}
	if p.City != "Москва" || p.Country != "Россия" {
		t.Errorf("city/country = %q/%q", p.City, p.Country)
	}
}

func TestNotFound(t *testing.T) {
	photon := photonServer(t, http.StatusOK, `{"features": []}`)
	defer photon.Close()
	nominatim := photonServer(t, http.StatusOK, `[]`)
	defer nominatim.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL
	c.NominatimURL = nominatim.URL

	_, err := c.Geocode(context.Background(), "nowhere")
	if !errors.Is(err, ErrNotFound) {
		t.Fatalf("err = %v, want ErrNotFound", err)
	}
}

func TestPhotonErrorFallsBack(t *testing.T) {
	photon := photonServer(t, http.StatusInternalServerError, `oops`)
	defer photon.Close()
	nominatim := photonServer(t, http.StatusOK, `[{
		"lat": "59.9343", "lon": "30.3351", "display_name": "Санкт-Петербург",
		"address": {"city": "Санкт-Петербург", "country": "Россия"}
	}]`)
	defer nominatim.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL
	c.NominatimURL = nominatim.URL

	p, err := c.Geocode(context.Background(), "Санкт-Петербург")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if p.Lat != 59.9343 || p.Lon != 30.3351 {
		t.Errorf("coords = %v,%v", p.Lat, p.Lon)
	}
}

func TestRateLimitSequential(t *testing.T) {
	photon := photonServer(t, http.StatusOK, `{
		"features": [{
			"geometry": {"coordinates": [30.3351, 59.9343]},
			"properties": {"name": "Санкт-Петербург", "state": "Санкт-Петербург", "country": "Россия"}
		}]
	}`)
	defer photon.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL

	for i := 0; i < 2; i++ {
		if _, err := c.Geocode(context.Background(), "Санкт-Петербург"); err != nil {
			t.Fatalf("call %d failed: %v", i+1, err)
		}
	}
}

func TestCityMatches(t *testing.T) {
	cases := []struct {
		resolved, expected string
		want               bool
	}{
		{"Донецк", "Донецк", true},
		{"г. Донецк", "Донецк", true},
		{"Донецк", "", true},
		{"", "Донецк", true},
		{"Донецкая область", "Донецк", false},
		{"Макеевка", "Донецк", false},
	}
	for _, c := range cases {
		if got := CityMatches(c.resolved, c.expected); got != c.want {
			t.Errorf("CityMatches(%q, %q) = %v, want %v", c.resolved, c.expected, got, c.want)
		}
	}
}

func TestExpectedCity(t *testing.T) {
	cases := map[string]string{
		"Мира 3е-43, Донецк":     "Донецк",
		"Мира 3е-43, 43":         "",
		"улица Ленина, д. 5":     "",
		"Мира 3е-43":             "",
		"18 Партизан 50, Донецк": "Донецк",
	}
	for query, want := range cases {
		if got := ExpectedCity(query); got != want {
			t.Errorf("ExpectedCity(%q) = %q, want %q", query, got, want)
		}
	}
}

// photon returns the same street name in another city; the requested city
// must make the client skip it and fall through to Nominatim.
func TestPhotonSkipsOtherCity(t *testing.T) {
	photon := photonServer(t, http.StatusOK, `{
		"features": [{
			"geometry": {"coordinates": [39.9479869, 48.3383817]},
			"properties": {"street": "Мира", "housenumber": "43", "city": "Макеевка", "state": "Донецкая область", "country": "Украина"}
		}, {
			"geometry": {"coordinates": [37.8178294, 48.0173054]},
			"properties": {"street": "Мира", "housenumber": "43", "city": "Зугрэс", "state": "Донецкая область", "country": "Украина"}
		}]}`)
	defer photon.Close()
	nominatim := photonServer(t, http.StatusOK, `[{
		"lat": "48.0173054", "lon": "37.8178294", "display_name": "улица Мира, Донецк",
		"address": {"city": "Донецк", "state": "Донецкая область", "country": "Украина"}
	}]`)
	defer nominatim.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL
	c.NominatimURL = nominatim.URL

	p, err := c.GeocodeCity(context.Background(), "Мира 3е-43, Донецк", "Донецк")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if p.City != "Донецк" || p.Lat != 48.0173054 {
		t.Errorf("point = %+v, want result from Nominatim", p)
	}
}

// A matching Photon candidate must be used without a Nominatim request.
func TestPhotonPrefersRequestedCity(t *testing.T) {
	photon := photonServer(t, http.StatusOK, `{
		"features": [{
			"geometry": {"coordinates": [39.9479869, 48.3383817]},
			"properties": {"street": "Мира", "housenumber": "43", "city": "Макеевка", "country": "Украина"}
		}, {
			"geometry": {"coordinates": [37.8178294, 48.0173054]},
			"properties": {"street": "Мира", "housenumber": "43", "city": "Донецк", "country": "Украина"}
		}]}`)
	defer photon.Close()
	nominatim := photonServer(t, http.StatusInternalServerError, `oops`)
	defer nominatim.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL
	c.NominatimURL = nominatim.URL

	p, err := c.GeocodeCity(context.Background(), "Мира 3е-43", "Донецк")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if p.City != "Донецк" || p.Lat != 48.0173054 {
		t.Errorf("point = %+v, want Donetsk candidate", p)
	}
}

// GeocodeInCountry must restrict Nominatim to the given country so that a
// same-named city in another country is not picked.
func TestGeocodeInCountry(t *testing.T) {
	photon := photonServer(t, http.StatusOK, `{"features": []}`)
	defer photon.Close()

	var gotCountry string
	nominatim := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotCountry = r.URL.Query().Get("countrycodes")
		w.Header().Set("Content-Type", "application/json")
		w.Write([]byte(`[{
			"lat": "48.0365179", "lon": "37.8100546", "display_name": "улица Кутузова, Донецк",
			"address": {"city": "Донецк", "country": "Украина", "country_code": "ua"}
		}]`))
	}))
	defer nominatim.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL
	c.NominatimURL = nominatim.URL

	p, err := c.GeocodeInCountry(context.Background(), "Кутузова 25-14, Донецк", "Донецк", "ua")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if gotCountry != "ua" {
		t.Errorf("countrycodes = %q, want %q", gotCountry, "ua")
	}
	if p.CountryCode != "ua" || p.City != "Донецк" {
		t.Errorf("point = %+v, want Ukraine/Донецк", p)
	}
}

func TestStreetRelevant(t *testing.T) {
	cases := []struct {
		query string
		item  geoapifyItem
		want  bool
	}{
		{"Мира 3е-43, Донецк", geoapifyItem{Street: "Мира проспект", City: "Донецк"}, true},
		{"Артема 108-5, Донецк", geoapifyItem{Street: "Артёма улица", City: "Донецк"}, true},
		{"Будапештская 4-14, Донецк", geoapifyItem{Street: "4-й Гвардейский проспект", City: "Донецк"}, false},
		{"Будапештская 4-14, Донецк", geoapifyItem{ResultType: "city", Name: "Донецк", City: "Донецк"}, false},
		{"14-75, Донецк", geoapifyItem{Street: "Савченко улица", City: "Донецк"}, true},
	}
	for _, c := range cases {
		if got := c.item.addressLevel() && streetRelevant(c.query, c.item); got != c.want {
			t.Errorf("%q vs %+v = %v, want %v", c.query, c.item, got, c.want)
		}
	}
}

// Geoapify is preferred when it has a street-level result in the right city,
// and its country filter is passed through.
func TestGeoapifyPreferred(t *testing.T) {
	var gotFilter string
	geo := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotFilter = r.URL.Query().Get("filter")
		w.Header().Set("Content-Type", "application/json")
		w.Write([]byte(`{"results": [
			{"lat": 48.33, "lon": 39.94, "result_type": "city", "name": "Донецк", "city": "Донецк", "country_code": "ru"},
			{"lat": 48.02, "lon": 37.80, "result_type": "building", "street": "Мира проспект", "housenumber": "43",
			 "city": "Донецк", "country": "Украина", "country_code": "ua"}
		]}`))
	}))
	defer geo.Close()
	photon := photonServer(t, http.StatusOK, `{"features": []}`)
	defer photon.Close()
	nominatim := photonServer(t, http.StatusOK, `[]`)
	defer nominatim.Close()

	c := New("test-agent")
	c.PhotonURL = photon.URL
	c.NominatimURL = nominatim.URL
	c.GeoapifyURL = geo.URL
	c.GeoapifyKey = "test-key"

	p, err := c.GeocodeInCountry(context.Background(), "Мира 3е-43, Донецк", "Донецк", "ua")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if gotFilter != "countrycode:ua" {
		t.Errorf("filter = %q, want countrycode:ua", gotFilter)
	}
	if p.CountryCode != "ua" || p.Lat != 48.02 {
		t.Errorf("point = %+v, want Ukrainian result", p)
	}
}
