package osrm

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"

	"waterdelivery/desktop/internal/routesort/models"
)

// Client talks to public OSRM servers. Servers are tried in order so a busy
// demo instance never takes the app down.
type Client struct {
	Bases     []string
	UserAgent string
	HTTP      *http.Client
}

// Leg is the travel summary between two consecutive stops.
type Leg struct {
	Duration float64 `json:"duration"`
	Distance float64 `json:"distance"`
}

// Route is a road route through the given points.
type Route struct {
	Geometry []models.LatLng `json:"geometry"`
	Legs     []Leg           `json:"legs"`
}

// Trip is an optimized visit order returned by the OSRM trip plugin.
type Trip struct {
	Order    []int // Order[tripPos] = index in the input points
	Geometry []models.LatLng
	Legs     []Leg
}

// FindTrip solves the travelling salesman problem on the road network.
// With roundtrip=false the route is open: it starts at source (depot) and ends
// at any stop. destination is "any" for an open end.
func (c *Client) FindTrip(ctx context.Context, pts []models.Point, roundtrip bool, source, destination string) (*Trip, error) {
	if len(pts) < 2 {
		return &Trip{Order: []int{0}}, nil
	}
	path := coords(pts)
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
		out := &Trip{
			Order: make([]int, len(pts)),
			Legs:  resp.Trips[0].Legs,
		}
		// waypoints come in input order; waypoint_index is the visit position.
		for i, w := range resp.Waypoints {
			if w.WaypointIndex < 0 || w.WaypointIndex >= len(pts) {
				return nil, fmt.Errorf("osrm: bad trip order")
			}
			out.Order[w.WaypointIndex] = i
		}
		for _, p := range resp.Trips[0].Geometry.Coordinates {
			out.Geometry = append(out.Geometry, models.LatLng{Lat: p[1], Lon: p[0]})
		}
		return out, nil
	}
	return nil, fmt.Errorf("серверы маршрутизации недоступны")
}

func New(userAgent string) *Client {
	return &Client{
		Bases: []string{
			"https://routing.openstreetmap.de/routed-car",
			"https://router.project-osrm.org",
		},
		UserAgent: userAgent,
		HTTP:      &http.Client{Timeout: 30 * time.Second},
	}
}

func coords(pts []models.Point) string {
	var b strings.Builder
	for i, p := range pts {
		if i > 0 {
			b.WriteByte(';')
		}
		fmt.Fprintf(&b, "%.6f,%.6f", p.Lon, p.Lat)
	}
	return b.String()
}

func (c *Client) get(ctx context.Context, url string) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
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
		io.Copy(io.Discard, resp.Body)
		return nil, fmt.Errorf("osrm: http %d", resp.StatusCode)
	}
	return io.ReadAll(io.LimitReader(resp.Body, 32<<20))
}

// TableDurations returns the travel time matrix in seconds.
func (c *Client) TableDurations(ctx context.Context, pts []models.Point) ([][]float64, error) {
	if len(pts) < 2 {
		return nil, fmt.Errorf("osrm: matrix needs at least two points")
	}
	path := coords(pts)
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

// BuildRoute returns the road route through the points in order.
func (c *Client) BuildRoute(ctx context.Context, pts []models.Point) (*Route, error) {
	if len(pts) < 2 {
		return &Route{}, nil
	}
	path := coords(pts)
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
		for _, c := range resp.Routes[0].Geometry.Coordinates {
			out.Geometry = append(out.Geometry, models.LatLng{Lat: c[1], Lon: c[0]})
		}
		return out, nil
	}
	return nil, fmt.Errorf("серверы маршрутизации недоступны")
}
