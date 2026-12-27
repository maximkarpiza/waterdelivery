param(
    [string]$ConfigPath = "$env:USERPROFILE\.config\waterdelivery\amvera-pg.json"
)
$ErrorActionPreference = "Stop"
$s = Get-Content $ConfigPath -Raw | ConvertFrom-Json
$url = "postgresql://wd_client:$($s.clientPassword)@$($s.host):5432/waterdelivery?sslmode=prefer"
$escaped = $url.Replace('\', '\\').Replace('"', '\"')
$out = Join-Path $PSScriptRoot "..\src-tauri\src\db_url_local.rs"
$rs = @"
// Сгенерировано scripts/gen-db-url.ps1 — в git не коммитить.
pub const DEFAULT_DB_URL: &str = "$escaped";
"@
Set-Content -Path $out -Value $rs -Encoding UTF8
Write-Host "db_url_local.rs generated"
