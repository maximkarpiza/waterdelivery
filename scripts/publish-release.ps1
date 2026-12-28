# Публикация релиза WaterDelivery в GitHub (Windows-установщик + Android APK)
# и в публичную папку Яндекс.Диска (равноправно с GitHub).
# Требует gh (GitHub CLI) с выполненным `gh auth login` и ~/.config/waterdelivery/yandex-disk.json.
param(
    [string]$Version = "1.0.30",
    [string]$Setup = "bin\WaterDelivery-Setup-$Version.exe",
    [string]$Apk = "bin\WaterDelivery-$Version.apk",
    [string]$Notes = ""
)
$ErrorActionPreference = "Stop"
if (-not (Test-Path $Setup)) { throw "Не найден установщик: $Setup (соберите `npm run tauri build` и скопируйте в bin)" }
if (-not (Test-Path $Apk)) { throw "Не найден APK: $Apk" }
if (-not $Notes) { $Notes = "WaterDelivery $Version — Rust + Tauri 2, новый интерфейс «Водовоз»." }
$assets = @($Setup, $Apk)
$env:Path += ";C:\Program Files\Git\cmd"
$existing = gh release view "v$Version" 2>$null
if ($LASTEXITCODE -eq 0) {
    gh release upload "v$Version" @assets --clobber
} else {
    gh release create "v$Version" @assets --target main --title "WaterDelivery $Version" --notes $Notes
}
& (Join-Path $PSScriptRoot "publish-yandex.ps1") -Version $Version -Setup $Setup -Apk $Apk -Notes $Notes
Write-Host "Релиз v$Version опубликован в GitHub и Яндекс.Диске"
