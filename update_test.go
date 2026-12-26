//go:build windows

package main

import "testing"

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
