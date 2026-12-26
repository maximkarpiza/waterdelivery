param(
  [string]$ConfigPath = "$env:USERPROFILE\.config\waterdelivery\amvera-pg.json"
)
$ErrorActionPreference = "Stop"
$s = Get-Content $ConfigPath -Raw | ConvertFrom-Json
$url = "postgresql://wd_client:$($s.clientPassword)@$($s.host):5432/waterdelivery?sslmode=prefer"
$escaped = $url.Replace('\', '\\').Replace('"', '\"')
$go = @"
package main

func init() {
	if defaultDBURL == "" {
		defaultDBURL = "$escaped"
	}
}
"@
Set-Content -Path (Join-Path $PSScriptRoot "..\db_url_local.go") -Value $go -Encoding UTF8
Write-Host "db_url_local.go generated"
