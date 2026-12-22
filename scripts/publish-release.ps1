# Ручной релиз WaterDelivery на GitHub (Windows NSIS + подпись автообновления + latest.json).
# Пример: powershell -ExecutionPolicy Bypass -File scripts\publish-release.ps1 -Version 0.1.3 -Notes "Что нового"
# Требуется gh CLI с авторизацией и собранный/собираемый проект.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Notes = "",
    [switch]$SkipBuild,
    [string]$ApkPath = "",
    [string]$ConfigPath = (Join-Path $env:USERPROFILE '.config\waterdelivery\amvera-pg.json'),
    [string]$Repo = 'maximkarpiza/waterdelivery'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Test-Path $ConfigPath)) { throw "Не найден файл секретов: $ConfigPath" }
$cfg = Get-Content $ConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json

if (-not $SkipBuild) {
    if (-not $cfg.updaterKeyPath -or -not (Test-Path $cfg.updaterKeyPath)) {
        throw 'Не найден ключ подписи обновлений (updaterKeyPath в amvera-pg.json)'
    }
    $env:WD_CLIENT_DATABASE_URL = "postgresql://wd_client:$($cfg.clientPassword)@$($cfg.host):5432/waterdelivery?sslmode=prefer"
    $env:TAURI_SIGNING_PRIVATE_KEY = $cfg.updaterKeyPath
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $cfg.updaterPassword
    Push-Location (Join-Path $root 'apps\client')
    try {
        npm run build
        if ($LASTEXITCODE -ne 0) { throw 'Сборка фронтенда не удалась' }
        npx tauri build --bundles nsis
        if ($LASTEXITCODE -ne 0) { throw 'Сборка Windows-релиза не удалась' }
    } finally {
        Pop-Location
    }
}

$bundleDir = Join-Path $root 'target\release\bundle\nsis'
$exeName = "WaterDelivery_${Version}_x64-setup.exe"
$exe = Join-Path $bundleDir $exeName
$sigFile = "$exe.sig"
if (-not (Test-Path $exe)) { throw "Не найден установщик: $exe (соберите релиз той же версии)" }
if (-not (Test-Path $sigFile)) { throw "Не найдена подпись обновления: $sigFile (нужен TAURI_SIGNING_PRIVATE_KEY при сборке)" }

$signature = (Get-Content $sigFile -Raw).Trim()
$tag = "v$Version"
$url = "https://github.com/$Repo/releases/download/$tag/$exeName"
$pubDate = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
$latest = [ordered]@{
    version   = $Version
    notes     = $Notes
    pub_date  = $pubDate
    platforms = [ordered]@{
        'windows-x86_64' = [ordered]@{
            signature = $signature
            url       = $url
        }
    }
}
$latestPath = Join-Path $bundleDir 'latest.json'
[IO.File]::WriteAllText($latestPath, ($latest | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding($false)))

$files = @($exe, $sigFile, $latestPath)
if ($ApkPath) {
    if (-not (Test-Path $ApkPath)) { throw "Не найден APK: $ApkPath" }
    $apkDest = Join-Path $bundleDir "WaterDelivery-$Version.apk"
    Copy-Item $ApkPath $apkDest -Force
    $files += $apkDest
}

$existing = & gh release view $tag -R $Repo 2>$null
if ($LASTEXITCODE -eq 0) {
    & gh release upload $tag @files --clobber -R $Repo
    if ($LASTEXITCODE -ne 0) { throw 'Не удалось загрузить файлы в релиз' }
} else {
    & gh release create $tag @files --title "WaterDelivery $Version" --notes $Notes --latest -R $Repo
    if ($LASTEXITCODE -ne 0) { throw 'Не удалось создать релиз' }
}
Write-Output "Релиз опубликован: https://github.com/$Repo/releases/tag/$tag"
