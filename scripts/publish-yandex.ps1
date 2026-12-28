# Публикация релиза WaterDelivery в публичную папку Яндекс.Диска (+ latest.json).
# Токен и публичная ссылка: ~/.config/waterdelivery/yandex-disk.json (в git не коммитить).
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Setup = "bin\WaterDelivery-Setup-$Version.exe",
    [string]$Apk = "bin\WaterDelivery-$Version.apk",
    [string]$Notes = ""
)
$ErrorActionPreference = "Stop"
$cfgPath = Join-Path $env:USERPROFILE ".config\waterdelivery\yandex-disk.json"
if (-not (Test-Path $cfgPath)) { throw "Нет конфигурации Яндекс.Диска: $cfgPath" }
$cfg = Get-Content $cfgPath -Raw | ConvertFrom-Json
$token = [string]$cfg.token
if (-not $token) { throw "В $cfgPath нет token" }
$folder = if ($cfg.folder) { [string]$cfg.folder } else { "disk:/WaterDelivery" }
$headers = @{ Authorization = "OAuth $token" }
$api = "https://cloud-api.yandex.net/v1/disk/resources"

function Upload-YandexFile([string]$localPath, [string]$remotePath, [string]$contentType) {
    if (-not (Test-Path $localPath)) { throw "Не найден файл: $localPath" }
    $encoded = [uri]::EscapeDataString($remotePath)
    $up = Invoke-RestMethod -Uri "$api/upload?path=$encoded&overwrite=true" -Headers $headers -Method Get
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    if ($curl) {
        & curl.exe -sS -f -X PUT -H "Authorization: OAuth $token" -H "Expect:" -H "Content-Type: $contentType" --upload-file $localPath $up.href
        if ($LASTEXITCODE -ne 0) { throw "Ошибка загрузки в Яндекс.Диск: $remotePath (curl $LASTEXITCODE)" }
    } else {
        Invoke-RestMethod -Uri $up.href -Headers $headers -Method Put -InFile $localPath -ContentType $contentType | Out-Null
    }
}

$setupName = Split-Path $Setup -Leaf
$apkName = Split-Path $Apk -Leaf
Upload-YandexFile $Setup "$folder/$setupName" "application/vnd.microsoft.portable-executable"
Upload-YandexFile $Apk "$folder/$apkName" "application/vnd.android.package-archive"

$manifest = [ordered]@{
    version = $Version
    body    = $Notes
    windows = [ordered]@{ name = $setupName; size = (Get-Item $Setup).Length }
    android = [ordered]@{ name = $apkName; size = (Get-Item $Apk).Length }
} | ConvertTo-Json -Depth 4
$tmp = [System.IO.Path]::GetTempFileName()
[System.IO.File]::WriteAllText($tmp, $manifest, (New-Object System.Text.UTF8Encoding($false)))
try {
    Upload-YandexFile $tmp "$folder/latest.json" "application/json"
} finally {
    Remove-Item $tmp -Force -ErrorAction SilentlyContinue
}

$pub = [string]$cfg.public_url
if (-not $pub) {
    $meta = Invoke-RestMethod -Uri "$api?path=$([uri]::EscapeDataString($folder))" -Headers $headers -Method Get
    $pub = [string]$meta.public_url
}
Write-Host "Яндекс.Диск: релиз $Version загружен ($pub)"
