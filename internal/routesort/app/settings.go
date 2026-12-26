package app

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"

	"waterdelivery/desktop/internal/routesort/models"
)

const settingsFile = "geocoder.json"

const defaultGroupRadius = 100

type fileSettings struct {
	GeoapifyKey   string   `json:"geoapifyKey"`
	GroupRadius   *int     `json:"groupRadius"`
	ReturnToDepot *bool    `json:"returnToDepot"`
	Places        []string `json:"places"`
}

func settingsFilePath(dataDir string) string {
	return filepath.Join(dataDir, settingsFile)
}

// loadSettings reads local settings. The API key is never compiled into the
// binary.
func loadSettings(dataDir string) models.Settings {
	st := models.Settings{
		GeoapifyKey:   strings.TrimSpace(os.Getenv("GEOAPIFY_API_KEY")),
		GroupRadius:   defaultGroupRadius,
		ReturnToDepot: true,
	}
	b, err := os.ReadFile(settingsFilePath(dataDir))
	if err != nil {
		return st
	}
	var f fileSettings
	if err := json.Unmarshal(b, &f); err != nil {
		return st
	}
	if st.GeoapifyKey == "" {
		st.GeoapifyKey = strings.TrimSpace(f.GeoapifyKey)
	}
	if f.GroupRadius != nil {
		st.GroupRadius = clampGroupRadius(*f.GroupRadius)
	}
	if f.ReturnToDepot != nil {
		st.ReturnToDepot = *f.ReturnToDepot
	}
	st.Places = cleanPlaces(f.Places)
	return st
}

func cleanPlaces(in []string) []string {
	out := make([]string, 0, len(in))
	seen := map[string]bool{}
	for _, p := range in {
		p = strings.TrimSpace(p)
		if p == "" || seen[strings.ToLower(p)] {
			continue
		}
		seen[strings.ToLower(p)] = true
		out = append(out, p)
	}
	return out
}

func clampGroupRadius(m int) int {
	if m < 0 {
		return 0
	}
	if m > 1000 {
		return 1000
	}
	return m
}

// GetSettings returns the current settings.
func (s *Service) GetSettings() models.Settings {
	s.mu.Lock()
	defer s.mu.Unlock()
	return models.Settings{
		GeoapifyKey:   s.geo.GeoapifyKey,
		GroupRadius:   s.groupRadius,
		ReturnToDepot: s.returnToDepot,
		Places:        cleanPlaces(s.places),
	}
}

// SaveSettings persists the settings locally and applies them right away.
func (s *Service) SaveSettings(st models.Settings) error {
	s.mu.Lock()
	defer s.mu.Unlock()

	key := strings.TrimSpace(st.GeoapifyKey)
	radius := clampGroupRadius(st.GroupRadius)
	b, err := json.MarshalIndent(fileSettings{
		GeoapifyKey:   key,
		GroupRadius:   &radius,
		ReturnToDepot: &st.ReturnToDepot,
		Places:        cleanPlaces(st.Places),
	}, "", "  ")
	if err != nil {
		return err
	}
	if err := os.WriteFile(s.settingsPath, append(b, '\n'), 0o600); err != nil {
		return err
	}
	s.geo.GeoapifyKey = key
	s.groupRadius = radius
	s.returnToDepot = st.ReturnToDepot
	s.places = cleanPlaces(st.Places)
	return nil
}
