param(
  [string]$Version = "",
  [string]$Notes = "",
  [string]$Repo = "maximkarpiza/waterdelivery",
  [switch]$DryRun
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

if (-not $Version) {
  $config = Get-Content (Join-Path $root "build\config.yml") -Raw -Encoding UTF8
  $info = $config.Substring($config.IndexOf("info:"))
  $m = [regex]::Match($info, '(?m)^\s*version:\s*"([^"]+)"')
  if (-not $m.Success) { throw "Не удалось определить версию из build/config.yml" }
  $Version = $m.Groups[1].Value
}
$tag = "v$Version"
$installer = Join-Path $root "bin\WaterDelivery-amd64-installer.exe"
$apk = Join-Path $root "build\android\app\build\outputs\apk\debug\WaterDelivery-$Version.apk"

foreach ($f in @($installer, $apk)) {
  if (-not (Test-Path $f)) { throw "Не найден артефакт сборки: $f" }
}

$stage = Join-Path $env:TEMP "wd-release-$Version"
New-Item -ItemType Directory -Force -Path $stage | Out-Null
$setupAsset = Join-Path $stage "WaterDelivery-Setup-$Version.exe"
$apkAsset = Join-Path $stage "WaterDelivery-$Version.apk"
Copy-Item -LiteralPath $installer -Destination $setupAsset -Force
Copy-Item -LiteralPath $apk -Destination $apkAsset -Force

if (-not $Notes) { $Notes = "WaterDelivery $Version" }

$args = @(
  "release", "create", $tag,
  $setupAsset, $apkAsset,
  "--repo", $Repo,
  "--title", "WaterDelivery $Version",
  "--notes", $Notes
)

if ($DryRun) {
  Write-Host "DRY RUN: gh $($args -join ' ')"
  Get-Item $setupAsset, $apkAsset | Select-Object Name, Length
  exit 0
}

$existing = gh release view $tag --repo $Repo 2>$null
if ($LASTEXITCODE -eq 0) { throw "Релиз $tag уже существует" }

& gh @args
if ($LASTEXITCODE -ne 0) { throw "Не удалось опубликовать релиз $tag" }
Write-Host "Опубликован релиз: https://github.com/$Repo/releases/tag/$tag"
