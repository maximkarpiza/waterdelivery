# Разработка, сборка и тесты (Go + Wails 3)

## Тулчейн

- Go 1.27 (`C:\Program Files\Go\bin`), модули `pgx/v5`, `ncruces/go-sqlite3` (WASM).
- Wails 3 CLI: `wails3` (`C:\Users\Maxim\go\bin\wails3.exe`), `task` (`C:\Users\Maxim\go\bin\task.exe`).
- Node.js 24+, npm.
- Windows: WebView2, NSIS (`C:\Program Files (x86)\NSIS\makensis.exe`, добавить в `PATH` для упаковки).
- Android: Android SDK (`ANDROID_HOME=C:\Android\sdk`), NDK 27.0.12077973, JDK 21 (`C:\Program Files\Microsoft\jdk-21.0.12.101-hotspot`), эмулятор AVD `utopia_api35` (Android 15).
- PostgreSQL-клиент 16 (`psql`, `pg_dump`, `pg_restore`) — `C:\Program Files\PostgreSQL\16\bin`.

## Секреты и окружение

Файл `~/.config/waterdelivery/amvera-pg.json` (не в git) содержит: `region`, `host`, `database`, `username` (`wdapp`), `superPassword`, `clientPassword`, `adminPassword`. Технический домен БД — на `.amvera.dev` (`.amvera.tech` заблокирован Рег.ру).

Строка подключения `wd_client` для сборки генерируется в `db_url_local.go` (файл в `.gitignore`):

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\gen-db-url.ps1
```

Переменные для разработки:

```powershell
$s = Get-Content (Join-Path $env:USERPROFILE '.config\waterdelivery\amvera-pg.json') -Raw | ConvertFrom-Json
$env:WD_DB_URL = "postgresql://wd_client:$($s.clientPassword)@$($s.host):5432/waterdelivery?sslmode=prefer"
$env:DATABASE_URL = "postgresql://postgres:$($s.superPassword)@$($s.host):5432/waterdelivery?sslmode=prefer"
```

## Команды

```powershell
# Go: сборка и тесты (в корне проекта; build/ios — шаблон Wails без main)
go build .
go test .

# Фронтенд (Vue 3 + Vite + Tailwind CSS)
cd frontend
npm install
npm run build
cd ..

# Windows: сборка (frontend + syso + exe) -> bin/WaterDelivery.exe
wails3 task windows:build

# Windows: NSIS-установщик -> bin/WaterDelivery-amd64-installer.exe
$env:PATH = "C:\Program Files (x86)\NSIS;$env:PATH"
wails3 task windows:package INSTALL_SCOPE=user

# Установка/обновление на текущем ПК (тихий режим)
# старый Tauri-клиент: & "$env:LOCALAPPDATA\WaterDelivery\uninstall.exe" /S
# новый установщик:   & .\bin\WaterDelivery-amd64-installer.exe /S
```

Локальная установка идёт в `%LOCALAPPDATA%\Programs\WaterDelivery`, данные — в `%APPDATA%\ru.ordercontrol.waterdelivery`.

### Android (эмулятор x86_64)

```powershell
# 1. Overlay и биндинги Wails под Android
wails3 android overlay:gen -out build/android/overlay.json -config build/config.yml
wails3 generate bindings -f '-tags android' -clean=true

# 2. Go-библиотека libwails.so под NDK (x86_64 — эмулятор)
$ndk = 'C:\Android\sdk\ndk\27.0.12077973\toolchains\llvm\prebuilt\windows-x86_64\bin'
$env:GOOS = 'android'; $env:GOARCH = 'amd64'; $env:CGO_ENABLED = '1'
$env:CC = "$ndk\x86_64-linux-android26-clang.cmd"
$env:CXX = "$ndk\x86_64-linux-android26-clang++.cmd"
go build -buildmode=c-shared -overlay build/android/overlay.json -tags android,debug -buildvcs=false `
  -o build/android/app/src/main/jniLibs/x86_64/libwails.so .

# 2a. То же для реальных устройств (arm64-v8a)
$env:GOARCH = 'arm64'
$env:CC = "$ndk\aarch64-linux-android26-clang.cmd"
$env:CXX = "$ndk\aarch64-linux-android26-clang++.cmd"
go build -buildmode=c-shared -overlay build/android/overlay.json -tags android,debug -buildvcs=false `
  -o build/android/app/src/main/jniLibs/arm64-v8a/libwails.so .

# 3. APK
$env:ANDROID_HOME = 'C:\Android\sdk'; $env:ANDROID_SDK_ROOT = 'C:\Android\sdk'
$env:JAVA_HOME = 'C:\Program Files\Microsoft\jdk-21.0.12.101-hotspot'
cd build\android
.\gradlew.bat assembleDebug --no-daemon
# APK: app\build\outputs\apk\debug\WaterDelivery-0.2.80.apk

# 4. Установка в эмулятор (чистая установка со сбросом старых данных)
adb uninstall ru.ordercontrol.waterdelivery
adb install app\build\outputs\apk\debug\WaterDelivery-0.2.80.apk
adb shell am start -W -n ru.ordercontrol.waterdelivery/com.wails.app.MainActivity
```

Замечания:

- Для `modernc.org/sqlite` Android 15 убивает процесс SIGSYS на `lstat` (syscall 6); драйвер заменён на `github.com/ncruces/go-sqlite3/driver`.
- `SnapshotStore` читает `kv.snapshot` частями через `substr(CAST(value AS BLOB), ...)`, чтобы не упираться в лимит CursorWindow (~2 МБ).
- `libwails.so` при 64-bit сборке: для реального устройства нужна библиотека `arm64-v8a` (в универсальном debug APK сейчас есть и `arm64-v8a`, и `x86_64`).

## Обновления и ручная публикация релиза (GitHub Releases)

Репозиторий: `maximkarpiza/waterdelivery`. Сборка ручная, без CI; релиз публикуется скриптом `scripts/publish-release.ps1` через `gh`.

1. Поднять версию в `build/config.yml`, `build/android/app/build.gradle`, `docs/development.md` и зафиксировать в `docs/migration.md`.
2. Собрать Windows-установщик (`wails3 task windows:build` + `wails3 task windows:package INSTALL_SCOPE=user`).
3. Собрать Android `libwails.so` под `arm64-v8a` (реальные устройства) и `x86_64` (эмулятор), затем `.\gradlew.bat assembleDebug` — APK получается универсальным.
4. Опубликовать:

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\publish-release.ps1 -Notes "Описание релиза"
# проверка без публикации: добавьте -DryRun
```

Скрипт создаёт тег `v<версия>` и загружает ассеты `WaterDelivery-Setup-<версия>.exe` и `WaterDelivery-<версия>.apk`. Эти имена ожидают обновления: Windows (`update.go`, GitHub API `releases/latest`) и Android (`UpdateManager.kt`, `checkUpdate`/`downloadAndInstallUpdate`). Пока релиз новой версии не опубликован, клиенты видят последний релиз GitHub и считают себя актуальными, если локальная версия новее.

Мост заказов в Google Таблицу (`bridge.go`, `google sheet bridge`) собирается только в Android-приложении (`//go:build android`); десктопная сборка заказы в таблицу не отправляет (`bridge_desktop.go` — пустая заглушка), поле `bridge_url` из настроек Windows убрано. `bridge_url` в облачных настройках по-прежнему используется Android для истории звонков; пустое значение отключает отправку.

## Версии

- Версия клиента Windows хранится в `build/config.yml` (`info.version`), сейчас `0.2.80`.
- Android: `build/android/app/build.gradle` (`versionName = "0.2.80"`, `versionCode = 81`).
- Правило: `MAJOR.MINOR.PATCH`, каждое изменение +1 к `PATCH`; при 100 → `MINOR+1`, `PATCH=0`.

## Тесты

- `go test .` — юнит-тесты, включая `sync_journal_test.go` (правила патчей/истории/мерджа адресов/рабочих дней).
- Интеграционный `TestLoginSyncIntegration` в `sync_journal_test.go` выполняется против облака при заданных `WD_DB_URL`, `WD_TEST_LOGIN`, `WD_TEST_PASSWORD`; без них — `t.Skip`.

## Данные и архив

- Облачная БД — Amvera Managed PostgreSQL (`msk1`), миграции в `migrations/`, схема и функции `api.*` — в [database.md](database.md).
- В текущем облаке `_sqlx_migrations` содержит только `0001`–`0005`, миграции `0006+` применялись вручную: `psql "$env:DATABASE_URL" -f migrations\0012_offline_sync.sql` (клиент PostgreSQL из `C:\Program Files\PostgreSQL\<версия>\bin`). Миграция `0012_offline_sync.sql` уже применена в облаке.
- Локальная SQLite-копия Windows: `%APPDATA%\ru.ordercontrol.waterdelivery\client_state.db`.
- Архив старого проекта: `~/.config/waterdelivery/archive/waterdelivery-go-2026-12-22.{bundle,zip}`.
