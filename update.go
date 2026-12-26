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
	"sync"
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

type updateDownloadState struct {
	Status     string `json:"status"` // idle | downloading | done | error
	Version    string `json:"version"`
	Path       string `json:"path"`
	Downloaded int64  `json:"downloaded"`
	Total      int64  `json:"total"`
	Percent    int    `json:"percent"`
	Error      string `json:"error,omitempty"`
	Ready      bool   `json:"ready"`
}

type updateDownloadInfo struct {
	VersionName string `json:"versionName"`
	AssetName   string `json:"assetName"`
	AssetURL    string `json:"assetUrl"`
	SizeBytes   int64  `json:"sizeBytes"`
}

var (
	updMu    sync.Mutex
	updState = updateDownloadState{Status: "idle"}
)

func updateProgressLocked() string {
	return string(mustJSONBytes(map[string]any{
		"ok":         true,
		"status":     updState.Status,
		"version":    updState.Version,
		"path":       updState.Path,
		"downloaded": updState.Downloaded,
		"total":      updState.Total,
		"percent":    updState.Percent,
		"error":      updState.Error,
		"ready":      updState.Ready,
	}))
}

func mustJSONBytes(v any) []byte {
	b, err := json.Marshal(v)
	if err != nil {
		return []byte(`{"ok":false,"error":"json error"}`)
	}
	return b
}

func setUpdProgress(status string, downloaded, total int64, errMsg string) {
	updMu.Lock()
	updState.Status = status
	updState.Downloaded = downloaded
	if total > 0 {
		updState.Total = total
	}
	if updState.Total > 0 {
		p := int(downloaded * 100 / updState.Total)
		if p < 0 {
			p = 0
		}
		if p > 100 {
			p = 100
		}
		updState.Percent = p
	} else {
		updState.Percent = 0
	}
	updState.Error = errMsg
	updMu.Unlock()
}

func fileStartsWithMZ(path string) bool {
	f, err := os.Open(path)
	if err != nil {
		return false
	}
	defer f.Close()
	magic := make([]byte, 2)
	n, _ := io.ReadFull(f, magic)
	return n == 2 && magic[0] == 'M' && magic[1] == 'Z'
}

func safeUpdateVersion(version string) string {
	v := regexp.MustCompile(`[^0-9A-Za-z._-]`).ReplaceAllString(version, "")
	if v == "" {
		v = "latest"
	}
	return v
}

// StartUpdateDownload запускает (или продолжает после обрыва) загрузку
// установщика в %TEMP%. Прогресс читается через UpdateProgress.
func (s *Service) StartUpdateDownload(infoJSON string) string {
	var info updateDownloadInfo
	if err := json.Unmarshal([]byte(infoJSON), &info); err != nil || info.AssetURL == "" {
		return mustJSON(map[string]any{"ok": false, "error": "Некорректные данные обновления"})
	}
	if err := safeAssetURL(info.AssetURL); err != nil {
		return mustJSON(map[string]any{"ok": false, "error": err.Error()})
	}
	ver := safeUpdateVersion(info.VersionName)
	finalPath := filepath.Join(os.TempDir(), "WaterDelivery-Setup-"+ver+".exe")
	partPath := finalPath + ".part"

	updMu.Lock()
	if updState.Status == "downloading" {
		out := updateProgressLocked()
		updMu.Unlock()
		return out
	}
	// Уже скачанный ранее установщик этой версии — сразу готов.
	if st, err := os.Stat(finalPath); err == nil && st.Size() >= 1024 &&
		(info.SizeBytes <= 0 || st.Size() == info.SizeBytes) && fileStartsWithMZ(finalPath) {
		updState = updateDownloadState{
			Status: "done", Version: info.VersionName, Path: finalPath,
			Downloaded: st.Size(), Total: st.Size(), Percent: 100, Ready: true,
		}
		out := updateProgressLocked()
		updMu.Unlock()
		return out
	}
	existing := int64(0)
	if st, err := os.Stat(partPath); err == nil {
		existing = st.Size()
		if info.SizeBytes > 0 && existing > info.SizeBytes {
			_ = os.Remove(partPath)
			existing = 0
		}
	}
	total := info.SizeBytes
	if total <= 0 {
		total = 0
	}
	updState = updateDownloadState{
		Status: "downloading", Version: info.VersionName, Path: finalPath,
		Downloaded: existing, Total: total, Percent: 0, Ready: false,
	}
	if total > 0 {
		updState.Percent = int(existing * 100 / total)
		if updState.Percent > 99 && existing < total {
			updState.Percent = 99
		}
	}
	out := updateProgressLocked()
	updMu.Unlock()
	go downloadUpdateFile(info, partPath, finalPath)
	return out
}

func downloadUpdateFile(info updateDownloadInfo, partPath, finalPath string) {
	failures := 0
	for {
		var existing int64
		if st, err := os.Stat(partPath); err == nil {
			existing = st.Size()
		}
		if info.SizeBytes > 0 && existing >= info.SizeBytes {
			finishUpdateDownload(info, partPath, finalPath)
			return
		}
		req, err := http.NewRequest(http.MethodGet, info.AssetURL, nil)
		if err != nil {
			setUpdFailure(existing, info.SizeBytes, "Некорректный адрес загрузки: "+err.Error())
			return
		}
		if existing > 0 {
			req.Header.Set("Range", "bytes="+strconv.FormatInt(existing, 10)+"-")
		}
		req.Header.Set("User-Agent", "WaterDelivery update")
		client := &http.Client{
			Transport: &http.Transport{
				Proxy:                 http.ProxyFromEnvironment,
				ResponseHeaderTimeout: 25 * time.Second,
				IdleConnTimeout:       30 * time.Second,
			},
			Timeout: 0,
		}
		resp, err := client.Do(req)
		if err != nil {
			if retryUpdateDownload(existing, nil, &failures) {
				continue
			}
			setUpdFailure(existing, info.SizeBytes, "Загрузка прервана: "+err.Error())
			return
		}

		restart := false
		switch resp.StatusCode {
		case http.StatusPartialContent:
			// Продолжаем с места обрыва.
		case http.StatusOK:
			if existing > 0 {
				// Сервер не поддержал Range — качаем заново.
				restart = true
				existing = 0
			}
		case http.StatusRequestedRangeNotSatisfiable:
			resp.Body.Close()
			if info.SizeBytes > 0 && existing >= info.SizeBytes {
				finishUpdateDownload(info, partPath, finalPath)
				return
			}
			_ = os.Remove(partPath)
			existing = 0
			resp, err = client.Get(info.AssetURL)
			if err != nil {
				if retryUpdateDownload(0, nil, &failures) {
					continue
				}
				setUpdFailure(0, info.SizeBytes, "Загрузка прервана: "+err.Error())
				return
			}
			if resp.StatusCode != http.StatusOK {
				resp.Body.Close()
				setUpdFailure(0, info.SizeBytes, fmt.Sprintf("Сервер вернул HTTP %d", resp.StatusCode))
				return
			}
		default:
			resp.Body.Close()
			setUpdFailure(existing, info.SizeBytes, fmt.Sprintf("Сервер вернул HTTP %d", resp.StatusCode))
			return
		}

		total := info.SizeBytes
		if total <= 0 && resp.ContentLength > 0 {
			if resp.StatusCode == http.StatusPartialContent {
				total = existing + resp.ContentLength
			} else {
				total = resp.ContentLength
			}
		}
		f, err := os.OpenFile(partPath, os.O_CREATE|os.O_WRONLY, 0o644)
		if err != nil {
			resp.Body.Close()
			setUpdFailure(existing, total, "Файл: "+err.Error())
			return
		}
		if restart || existing == 0 {
			_ = f.Truncate(0)
			existing = 0
		}
		if _, err := f.Seek(existing, io.SeekStart); err != nil {
			f.Close()
			resp.Body.Close()
			setUpdFailure(existing, total, "Файл: "+err.Error())
			return
		}
		downloaded := existing
		setUpdProgress("downloading", downloaded, total, "")

		buf := make([]byte, 64*1024)
		var readErr error
		for {
			n, rerr := resp.Body.Read(buf)
			if n > 0 {
				if _, werr := f.Write(buf[:n]); werr != nil {
					readErr = werr
					break
				}
				downloaded += int64(n)
				setUpdProgress("downloading", downloaded, total, "")
			}
			if rerr != nil {
				if rerr != io.EOF {
					readErr = rerr
				}
				break
			}
		}
		resp.Body.Close()
		_ = f.Close()

		if total > 0 && downloaded >= total {
			finishUpdateDownload(info, partPath, finalPath)
			return
		}
		if readErr == nil && (total <= 0 || downloaded == total) {
			finishUpdateDownload(info, partPath, finalPath)
			return
		}
		// Обрыв: если байты прибавились — продолжаем сразу, иначе с паузой.
		if retryUpdateDownload(downloaded, &existing, &failures) {
			continue
		}
		setUpdFailure(downloaded, total, "Загрузка прервана. Нажмите «Продолжить загрузку».")
		return
	}
}

func retryUpdateDownload(downloaded int64, prevExisting *int64, failures *int) bool {
	if prevExisting != nil && downloaded > *prevExisting {
		*failures = 0
	} else {
		*failures++
	}
	if *failures >= 5 {
		return false
	}
	time.Sleep(time.Duration(*failures+1) * time.Second)
	return true
}

func setUpdFailure(downloaded, total int64, msg string) {
	if total <= 0 {
		updMu.Lock()
		total = updState.Total
		updMu.Unlock()
	}
	setUpdProgress("error", downloaded, total, msg)
}

func finishUpdateDownload(info updateDownloadInfo, partPath, finalPath string) {
	st, err := os.Stat(partPath)
	if err != nil || st.Size() < 1024 {
		setUpdFailure(0, info.SizeBytes, "Файл обновления пустой или не найден")
		return
	}
	if info.SizeBytes > 0 && st.Size() != info.SizeBytes {
		setUpdFailure(st.Size(), info.SizeBytes, "Размер файла не совпадает с релизом")
		return
	}
	if !fileStartsWithMZ(partPath) {
		_ = os.Remove(partPath)
		setUpdFailure(0, info.SizeBytes, "Скачан не установщик Windows")
		return
	}
	_ = os.Remove(finalPath)
	if err := os.Rename(partPath, finalPath); err != nil {
		setUpdFailure(st.Size(), st.Size(), "Не удалось сохранить установщик: "+err.Error())
		return
	}
	updMu.Lock()
	updState = updateDownloadState{
		Status: "done", Version: info.VersionName, Path: finalPath,
		Downloaded: st.Size(), Total: st.Size(), Percent: 100, Ready: true,
	}
	updMu.Unlock()
}

// UpdateProgress возвращает текущее состояние загрузки обновления.
func (s *Service) UpdateProgress() string {
	updMu.Lock()
	defer updMu.Unlock()
	return updateProgressLocked()
}

// InstallDownloadedUpdate запускает уже скачанный установщик (кнопка «Установить»).
func (s *Service) InstallDownloadedUpdate() string {
	updMu.Lock()
	ready := updState.Ready && updState.Status == "done"
	path := updState.Path
	ver := updState.Version
	updMu.Unlock()
	if !ready || path == "" {
		return mustJSON(map[string]any{"ok": false, "error": "Обновление ещё не скачано"})
	}
	if _, err := os.Stat(path); err != nil || !fileStartsWithMZ(path) {
		updMu.Lock()
		updState.Status = "error"
		updState.Ready = false
		updState.Error = "Скачанный установщик не найден, скачайте заново"
		updMu.Unlock()
		return mustJSON(map[string]any{"ok": false, "error": "Скачанный установщик не найден, скачайте заново"})
	}
	if err := launchInstaller(path); err != nil {
		updMu.Lock()
		updState.Status = "error"
		updState.Ready = false
		updState.Error = "Запуск установщика: " + err.Error()
		updMu.Unlock()
		return mustJSON(map[string]any{"ok": false, "error": "Запуск установщика: " + err.Error()})
	}
	return mustJSON(map[string]any{"ok": true, "status": "install_started", "version": ver, "path": path})
}

func mustJSON(v any) string {
	b, err := json.Marshal(v)
	if err != nil {
		return `{"ok":false,"error":"json error"}`
	}
	return string(b)
}
