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

Tauri CLI доступен через `npx tauri` в `apps/client` (установлен `@tauri-apps/cli`). Сборка установщика: `npm run tauri build` при настроенных зависимостях Windows (WebView2, NSIS/WiX).

## CI (план)

GitHub Actions: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `npm ci && npm run build` в `apps/client`, сборка Windows; Android — после подключения Tauri Mobile.

## Версии

Версия проекта — `0.1.0`. Каждое изменение увеличивает PATCH на 1 (право пользователя); при 100 → MINOR+1, PATCH=0.

## Данные

- Текущая рабочая SQLite старого проекта: `C:\projects\waterdelivery\data\waterdelivery.db` (используется только для ETL).
- Локальный архив старого проекта: `~/.config\waterdelivery\archive\waterdelivery-go-2026-12-22.{bundle,zip}`.
