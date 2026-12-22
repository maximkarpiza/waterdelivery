# Резервная копия облачной БД WaterDelivery (Amvera PostgreSQL) через pg_dump.
# Запуск: powershell -ExecutionPolicy Bypass -File scripts\backup-db.ps1
# Пароль берётся из ~/.config/waterdelivery/amvera-pg.json и передаётся через PGPASSWORD.
param(
    [string]$ConfigPath = (Join-Path $env:USERPROFILE '.config\waterdelivery\amvera-pg.json'),
    [string]$BackupDir = (Join-Path $env:USERPROFILE '.config\waterdelivery\backups'),
    [int]$Keep = 14,
    [string]$PgDump = 'C:\Program Files\PostgreSQL\17\bin\pg_dump.exe'
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $ConfigPath)) { throw "Не найден файл конфигурации: $ConfigPath" }
if (-not (Test-Path $PgDump)) { throw "Не найден pg_dump: $PgDump" }

$cfg = Get-Content $ConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json
New-Item -ItemType Directory -Force -Path $BackupDir | Out-Null

$stamp = Get-Date -Format 'yyyy-MM-dd_HHmm'
$file = Join-Path $BackupDir "waterdelivery_$stamp.dump"
$log = Join-Path $BackupDir 'backup.log'

$env:PGPASSWORD = $cfg.superPassword
$env:PGSSLMODE = 'prefer'
try {
    & $PgDump -h $cfg.host -p 5432 -U postgres -d waterdelivery --format=custom --no-owner --no-privileges --file=$file 2>> $log
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $file) -or (Get-Item $file).Length -lt 1024) {
        throw "pg_dump завершился с кодом $LASTEXITCODE"
    }
    # Проверка целостности дампа (чтение оглавления)
    $pgRestore = Join-Path (Split-Path $PgDump) 'pg_restore.exe'
    if (Test-Path $pgRestore) {
        & $pgRestore --list $file | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'повреждённый дамп (pg_restore --list)' }
    }
    Add-Content -Path $log -Value ("{0} OK {1} ({2:N0} bytes)" -f (Get-Date -Format 's'), (Split-Path $file -Leaf), (Get-Item $file).Length)
    # Ротация: оставляем последние $Keep дампов
    Get-ChildItem $BackupDir -Filter 'waterdelivery_*.dump' |
        Sort-Object LastWriteTime -Descending |
        Select-Object -Skip $Keep |
        ForEach-Object {
            Remove-Item $_.FullName -Force
            Add-Content -Path $log -Value ("{0} REMOVED {1}" -f (Get-Date -Format 's'), $_.Name)
        }
    Write-Output "Бэкап создан: $file"
}
catch {
    if ((Test-Path $file) -and (Get-Item $file).Length -lt 1024) { Remove-Item $file -Force -ErrorAction SilentlyContinue }
    Add-Content -Path $log -Value ("{0} ERROR {1}" -f (Get-Date -Format 's'), $_.Exception.Message)
    throw
}
finally {
    Remove-Item Env:PGPASSWORD -ErrorAction SilentlyContinue
    Remove-Item Env:PGSSLMODE -ErrorAction SilentlyContinue
}
