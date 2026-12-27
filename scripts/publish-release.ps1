# Публикация релиза WaterDelivery в GitHub (Windows-установщик + Android APK).
# Требует gh (GitHub CLI) с выполненным `gh auth login`.
param(
    [string]$Version = "1.0.19",
    [string]$Setup = "target\release\bundle\nsis\WaterDelivery_${Version}_x64-setup.exe",
    [string]$Apk = "bin\WaterDelivery-${Version}.apk"
)
$ErrorActionPreference = "Stop"
if (-not (Test-Path $Setup)) { throw "Не найден установщик: $Setup (соберите `npm run tauri build`)" }
if (-not (Test-Path $Apk)) { throw "Не найден APK: $Apk" }
$assets = @($Setup, $Apk)
$env:Path += ";C:\Program Files\Git\cmd"
gh release create "v$Version" @assets --title "WaterDelivery $Version" --notes "WaterDelivery $Version — Rust + Tauri 2, новый интерфейс «Водовоз»."
Write-Host "Релиз v$Version опубликован"
