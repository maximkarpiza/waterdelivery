# Разработка, сборка и тесты

## Тулчейн

- Rust stable (1.98+, MSVC на Windows), цели Android: `rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android`.
- Node.js 24+ (проверено на 24.19), npm.
- Android SDK (`ANDROID_HOME=C:\Android\sdk`), NDK 27.0.12077973, JDK 21.
- PostgreSQL-клиент 16 (`psql`, `pg_dump`, `pg_restore`) — `C:\Program Files\PostgreSQL\16\bin`.

## Секреты и окружение

Файл `~/.config/waterdelivery/amvera-pg.json` (не в git) содержит: `region`, `host`, `database`, `username` (`wdapp`), `superPassword`, `clientPassword`, `adminPassword`.

Для `wd-admin`:

```powershell
$s = Get-Content (Join-Path $env:USERPROFILE '.config\waterdelivery\amvera-pg.json') -Raw | ConvertFrom-Json
$env:DATABASE_URL = "postgresql://postgres:$($s.superPassword)@$($s.host):5432/waterdelivery?sslmode=prefer"
```

Пароли для команд `wd-admin` передаются через переменные окружения (clap `env`): `WD_CLIENT_PASSWORD`, `WD_ADMIN_PASSWORD`.

Для клиента в разработке:

```powershell
$env:WD_DB_URL = "postgresql://wd_client:$($s.clientPassword)@$($s.host):5432/waterdelivery?sslmode=prefer"
```

Для релизной сборки клиента URL можно вшить: `$env:WD_CLIENT_DATABASE_URL = $env:WD_DB_URL` перед `cargo build -p waterdelivery-client`.

## Команды

```powershell
# тесты ядра и клиента (без сети)
cargo test --workspace

# администрирование БД
cargo run -p wd-admin -- migrate
$env:WD_CLIENT_PASSWORD = $s.clientPassword
cargo run -p wd-admin -- setup-roles
$env:WD_ADMIN_PASSWORD = $s.adminPassword
cargo run -p wd-admin -- set-admin-password
cargo run -p wd-admin -- import-sqlite --sqlite "C:\projects\waterdelivery\data\waterdelivery.db" --fresh

# интеграционные тесты с облачной БД (помечены #[ignore])
$env:WD_DB_HOST = $s.host; $env:WD_CLIENT_PASSWORD = $s.clientPassword; $env:WD_ADMIN_PASSWORD = $s.adminPassword
cargo test -p wd-db --test cloud_smoke -- --ignored
cargo test -p waterdelivery-client -- --ignored

# клиент
cd apps\client
npm install
npm run build
cd ..\..
cargo build -p waterdelivery-client
# запуск окна (в dev-режиме нужен WD_DB_URL)
.\target\debug\waterdelivery-client.exe
```

Tauri CLI доступен через `npx tauri` в `apps/client` (установлен `@tauri-apps/cli`). Сборка установщика Windows (NSIS, с вшитой строкой БД и подписью обновления):

```powershell
$env:WD_CLIENT_DATABASE_URL = $env:WD_DB_URL
$env:TAURI_SIGNING_PRIVATE_KEY = $s.updaterKeyPath
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $s.updaterPassword
cd apps\client; npx tauri build --bundles nsis
```

→ `target\release\bundle\nsis\WaterDelivery_<версия>_x64-setup.exe` и `.exe.sig`.

Ручной GitHub-релиз (Windows + `latest.json`; при необходимости `-ApkPath`):  
`pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\publish-release.ps1 -Version 0.1.4 -Notes "Что нового"`  
(ключи `updaterKeyPath`/`updaterPassword` и строка БД берутся из `~/.config/waterdelivery/amvera-pg.json`).

Android debug APK (из `apps/client`):
`$env:ANDROID_HOME='C:\Android\sdk'; $env:ANDROID_SDK_ROOT='C:\Android\sdk'; $env:NDK_HOME='C:\Android\sdk\ndk\27.0.12077973'; $env:JAVA_HOME='C:\Program Files\Microsoft\jdk-21.0.12.101-hotspot'; npx tauri android build --debug --apk --target aarch64` → `apps\client\src-tauri\gen\android\app\build\outputs\apk\universal\debug\app-universal-debug.apk`.

Эмулятор Android (AVD `utopia_api35`): `emulator -avd utopia_api35`; установка `adb install -r <apk>`; проверка звонка `adb emu gsm call 79990001122` / `adb emu gsm cancel 79990001122`. На эмуляторе проверены звонки, автозапуск после перезагрузки и фоновая синхронизация через WorkManager/JNI.

## Бэкапы и CI

- Ручной/плановый бэкап БД: `powershell -ExecutionPolicy Bypass -File scripts\backup-db.ps1` (использует `pg_dump` 17 из `C:\Program Files\PostgreSQL\17\bin`, пароль берёт из `~/.config/waterdelivery/amvera-pg.json`, пишет дампы в `~/.config/waterdelivery/backups`, проверяет `pg_restore --list`, оставляет 14 последних).
- Расписание (Task Scheduler, ежедневно в 03:00): `schtasks /Create /SC DAILY /TN "WaterDelivery Backup" /TR "powershell -ExecutionPolicy Bypass -File C:\projects\waterdelivery-rs\scripts\backup-db.ps1" /ST 03:00`.
- Восстановление: `pg_restore -h <host> -p 5432 -U postgres -d waterdelivery --sslmode=prefer --clean --if-exists <dump>` (в пустую/тестовую БД; при необходимости затем `wd-admin migrate`).
- CI: `.github/workflows/ci.yml` — `cargo test --workspace` и `npm ci && npm run build` в `apps/client` на Windows.

## Версии

Версия проекта — `0.1.13`. Каждое изменение увеличивает PATCH на 1 (право пользователя); при 100 → MINOR+1, PATCH=0.

## Данные

- Текущая рабочая SQLite старого проекта: `C:\projects\waterdelivery\data\waterdelivery.db` (используется только для ETL).
- Локальный архив старого проекта: `~/.config\waterdelivery\archive\waterdelivery-go-2026-12-22.{bundle,zip}`.
