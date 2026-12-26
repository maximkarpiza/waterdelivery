//go:build windows

package main

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"
)

func TestCurrentAppVersion(t *testing.T) {
	v := currentAppVersion()
	if len(v) < 5 || v[0] != '0' {
		t.Fatalf("currentAppVersion = %q", v)
	}
}

func TestCompareVersions(t *testing.T) {
	if compareVersions("0.2.53", "0.2.52") <= 0 {
		t.Fatal("0.2.53 must be newer than 0.2.52")
	}
	if compareVersions("v0.1.20", "0.2.52") >= 0 {
		t.Fatal("0.1.20 must be older than 0.2.52")
	}
	if compareVersions("0.2.52", "0.2.52") != 0 {
		t.Fatal("equal versions")
	}
}

func TestPickWindowsAsset(t *testing.T) {
	assets := []githubReleaseAsset{
		{Name: "WaterDelivery-0.2.53.apk", BrowserDownloadURL: "https://example/apk"},
		{Name: "WaterDelivery-Setup-0.2.53.exe", BrowserDownloadURL: "https://example/setup"},
		{Name: "WaterDelivery-Setup-0.2.53.exe.sig", BrowserDownloadURL: "https://example/sig"},
	}
	a := pickWindowsAsset("0.2.53", assets)
	if a == nil || a.Name != "WaterDelivery-Setup-0.2.53.exe" {
		t.Fatalf("picked asset = %+v", a)
	}
}

func TestSafeAssetURL(t *testing.T) {
	if err := safeAssetURL("https://github.com/maximkarpiza/waterdelivery/releases/download/v0.2.53/WaterDelivery-Setup-0.2.53.exe"); err != nil {
		t.Fatalf("valid URL rejected: %v", err)
	}
	if err := safeAssetURL("http://evil.example/setup.exe"); err == nil {
		t.Fatal("invalid URL accepted")
	}
}

func TestUpdateDownloadResumesAfterInterruption(t *testing.T) {
	data := append([]byte("MZ"), []byte(strings.Repeat("0123456789abcdef", 40000))...) // ~640 КБ
	total := len(data)
	cut := 120000
	var requests int
	var sawRange bool
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requests++
		start := 0
		rng := r.Header.Get("Range")
		if strings.HasPrefix(rng, "bytes=") {
			sawRange = true
			part := strings.TrimSuffix(strings.TrimPrefix(rng, "bytes="), "-")
			start, _ = strconv.Atoi(part)
		}
		if start > 0 {
			w.Header().Set("Content-Range", fmt.Sprintf("bytes %d-%d/%d", start, total-1, total))
			w.Header().Set("Content-Length", strconv.Itoa(total-start))
			w.WriteHeader(http.StatusPartialContent)
			_, _ = w.Write(data[start:])
			return
		}
		// Первый ответ: заявляем полный размер, отдаём часть и обрываем соединение.
		w.Header().Set("Content-Length", strconv.Itoa(total))
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(data[:cut])
		if f, ok := w.(http.Flusher); ok {
			f.Flush()
		}
		if hj, ok := w.(http.Hijacker); ok {
			if conn, _, err := hj.Hijack(); err == nil {
				_ = conn.Close()
			}
		}
	}))
	defer srv.Close()

	dir := t.TempDir()
	part := filepath.Join(dir, "setup.exe.part")
	final := filepath.Join(dir, "setup.exe")
	updMu.Lock()
	updState = updateDownloadState{Status: "downloading", Version: "test", Path: final, Total: int64(total)}
	updMu.Unlock()
	done := make(chan struct{})
	go func() {
		downloadUpdateFile(updateDownloadInfo{VersionName: "test", AssetURL: srv.URL, SizeBytes: int64(total)}, part, final)
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(15 * time.Second):
		t.Fatal("download timeout")
	}
	got, err := os.ReadFile(final)
	if err != nil {
		t.Fatalf("final file: %v", err)
	}
	if len(got) != total || string(got) != string(data) {
		t.Fatalf("downloaded size %d, want %d", len(got), total)
	}
	if !sawRange || requests < 2 {
		t.Fatalf("expected resume with Range, requests=%d sawRange=%v", requests, sawRange)
	}
	updMu.Lock()
	st := updState
	updMu.Unlock()
	if st.Status != "done" || !st.Ready || st.Percent != 100 {
		t.Fatalf("state = %+v", st)
	}
	if _, err := os.Stat(part); !os.IsNotExist(err) {
		t.Fatalf("part file must be renamed, stat err=%v", err)
	}
}
