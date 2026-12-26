//go:build windows

package main

import (
	_ "embed"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/wailsapp/wails/v3/pkg/application"
	"golang.org/x/sys/windows"
)

//go:embed build/config.yml
var buildConfigYAML string

const githubRepo = "maximkarpiza/waterdelivery"

type githubReleaseAsset struct {
	Name               string `json:"name"`
	BrowserDownloadURL string `json:"browser_download_url"`
	Size               int64  `json:"size"`
}

type githubRelease struct {
	TagName string               `json:"tag_name"`
	Body    string               `json:"body"`
	Assets  []githubReleaseAsset `json:"assets"`
}

func currentAppVersion() string {
	s := buildConfigYAML
	if i := strings.Index(s, "\ninfo:"); i >= 0 {
		s = s[i:]
	}
	re := regexp.MustCompile(`(?m)^\s*version:\s*"([^"]+)"`)
	if m := re.FindStringSubmatch(s); len(m) == 2 {
		return strings.TrimSpace(m[1])
	}
	return ""
}

func compareVersions(a, b string) int {
	pa := parseVersion(a)
	pb := parseVersion(b)
	if len(pa) == 0 || len(pb) == 0 {
		return 0
	}
	size := max(len(pa), len(pb))
	for i := 0; i < size; i++ {
		left, right := 0, 0
		if i < len(pa) {
			left = pa[i]
		}
		if i < len(pb) {
			right = pb[i]
		}
		if left != right {
			return left - right
		}
	}
	return 0
}

func parseVersion(name string) []int {
	cleaned := strings.TrimSpace(name)
	cleaned = strings.TrimPrefix(strings.TrimPrefix(cleaned, "v"), "V")
	cleaned = strings.Split(cleaned, "-")[0]
	cleaned = strings.Split(cleaned, "+")[0]
	if cleaned == "" {
		return nil
	}
	parts := strings.Split(cleaned, ".")
	out := make([]int, 0, len(parts))
	for _, p := range parts {
		n, err := strconv.Atoi(p)
		if err != nil {
			return nil
		}
		out = append(out, n)
	}
	return out
}

func pickWindowsAsset(tag string, assets []githubReleaseAsset) *githubReleaseAsset {
	want := "WaterDelivery-Setup-" + tag + ".exe"
	for i := range assets {
		if strings.EqualFold(assets[i].Name, want) {
			return &assets[i]
		}
	}
	for i := range assets {
		n := strings.ToLower(assets[i].Name)
		if strings.HasSuffix(n, ".exe") && strings.Contains(n, "waterdelivery") && strings.Contains(n, "setup") {
			return &assets[i]
		}
	}
	for i := range assets {
		n := strings.ToLower(assets[i].Name)
		if strings.HasSuffix(n, ".exe") && strings.Contains(n, "waterdelivery") {
			return &assets[i]
		}
	}
	return nil
}

func fetchLatestGitHubRelease() (*githubRelease, error) {
	client := &http.Client{Timeout: 15 * time.Second}
	req, err := http.NewRequest(http.MethodGet, "https://api.github.com/repos/"+githubRepo+"/releases/latest", nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Accept", "application/vnd.github+json")
	req.Header.Set("User-Agent", "WaterDelivery ("+runtime.GOOS+") "+currentAppVersion())
	resp, err := client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("GitHub API: HTTP %d", resp.StatusCode)
	}
	var release githubRelease
	if err := json.NewDecoder(io.LimitReader(resp.Body, 2<<20)).Decode(&release); err != nil {
		return nil, err
	}
	return &release, nil
}

// CheckUpdate проверяет последний релиз на GitHub и возвращает данные об обновлении.
func (s *Service) CheckUpdate() string {
	current := currentAppVersion()
	release, err := fetchLatestGitHubRelease()
	if err != nil {
		return mustJSON(map[string]any{
			"available": false,
			"status":    "error",
			"error":     err.Error(),
		})
	}
	version := strings.TrimPrefix(strings.TrimPrefix(strings.TrimSpace(release.TagName), "v"), "V")
	if version == "" || compareVersions(version, current) <= 0 {
		return mustJSON(map[string]any{
			"available":          false,
			"status":             "up_to_date",
			"currentVersionName": current,
		})
	}
	asset := pickWindowsAsset(version, release.Assets)
	if asset == nil {
		return mustJSON(map[string]any{
			"available": false,
			"status":    "error",
			"error":     "В релизе нет установщика Windows",
		})
	}
	return mustJSON(map[string]any{
		"available":   true,
		"status":      "available",
		"versionName": version,
		"notes":       strings.TrimSpace(release.Body),
		"info": map[string]any{
			"versionName": version,
			"notes":       strings.TrimSpace(release.Body),
			"assetName":   asset.Name,
			"assetUrl":    asset.BrowserDownloadURL,
			"sizeBytes":   asset.Size,
		},
	})
}

func safeAssetURL(raw string) error {
	u, err := url.Parse(raw)
	if err != nil {
		return err
	}
	if u.Scheme != "https" {
		return fmt.Errorf("небезопасная ссылка")
	}
	host := strings.ToLower(u.Hostname())
	switch {
	case host == "github.com",
		host == "objects.githubusercontent.com",
		host == "github-releases.githubusercontent.com",
		host == "release-assets.githubusercontent.com":
		return nil
	default:
		return fmt.Errorf("чужой домен загрузки: %s", host)
	}
}

// DownloadInstallUpdate скачивает установщик из релиза GitHub и запускает его.
func (s *Service) DownloadInstallUpdate(infoJSON string) string {
	var info struct {
		VersionName string `json:"versionName"`
		AssetName   string `json:"assetName"`
		AssetURL    string `json:"assetUrl"`
		SizeBytes   int64  `json:"sizeBytes"`
	}
	if err := json.Unmarshal([]byte(infoJSON), &info); err != nil || info.AssetURL == "" {
		return mustJSON(map[string]any{"ok": false, "error": "Некорректные данные обновления"})
	}
	if err := safeAssetURL(info.AssetURL); err != nil {
		return mustJSON(map[string]any{"ok": false, "error": err.Error()})
	}
	client := &http.Client{Timeout: 10 * time.Minute}
	resp, err := client.Get(info.AssetURL)
	if err != nil {
		return mustJSON(map[string]any{"ok": false, "error": "Скачивание: " + err.Error()})
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return mustJSON(map[string]any{"ok": false, "error": fmt.Sprintf("HTTP %d", resp.StatusCode)})
	}
	safeVer := regexp.MustCompile(`[^0-9A-Za-z._-]`).ReplaceAllString(info.VersionName, "")
	if safeVer == "" {
		safeVer = "latest"
	}
	name := "WaterDelivery-Setup-" + safeVer + ".exe"
	path := filepath.Join(os.TempDir(), name)
	f, err := os.Create(path)
	if err != nil {
		return mustJSON(map[string]any{"ok": false, "error": "Файл: " + err.Error()})
	}
	written, copyErr := io.Copy(f, io.LimitReader(resp.Body, 300<<20))
	closeErr := f.Close()
	if copyErr != nil || closeErr != nil {
		_ = os.Remove(path)
		return mustJSON(map[string]any{"ok": false, "error": "Запись обновления не удалась"})
	}
	if written < 1024 {
		_ = os.Remove(path)
		return mustJSON(map[string]any{"ok": false, "error": "Файл обновления пустой"})
	}
	if info.SizeBytes > 0 && written != info.SizeBytes {
		_ = os.Remove(path)
		return mustJSON(map[string]any{"ok": false, "error": "Размер файла не совпадает с релизом"})
	}
	head, err := os.Open(path)
	if err != nil {
		return mustJSON(map[string]any{"ok": false, "error": err.Error()})
	}
	magic := make([]byte, 2)
	_, _ = io.ReadFull(head, magic)
	_ = head.Close()
	if magic[0] != 'M' || magic[1] != 'Z' {
		_ = os.Remove(path)
		return mustJSON(map[string]any{"ok": false, "error": "Скачан не установщик Windows"})
	}
	if err := launchInstaller(path); err != nil {
		return mustJSON(map[string]any{"ok": false, "error": "Запуск установщика: " + err.Error()})
	}
	return mustJSON(map[string]any{
		"ok":     true,
		"status": "install_started",
		"path":   path,
	})
}

func launchInstaller(path string) error {
	cmd := exec.Command("cmd", "/C", `timeout /t 2 /nobreak >nul & start "" "`+path+`" /S`)
	cmd.SysProcAttr = &syscall.SysProcAttr{CreationFlags: windows.CREATE_NEW_PROCESS_GROUP}
	if err := cmd.Start(); err != nil {
		return err
	}
	go func() {
		_ = cmd.Wait()
		quitApplication()
	}()
	return nil
}

func quitApplication() {
	defer func() {
		_ = recover()
	}()
	if app := application.Get(); app != nil {
		app.Quit()
	}
}

func mustJSON(v any) string {
	b, err := json.Marshal(v)
	if err != nil {
		return `{"ok":false,"error":"json error"}`
	}
	return string(b)
}
